use super::{SongKitId, discipline};
use crate::{
    SAMPLE_RATE,
    e8_ontology::{RootId, cadence_resolve, coxeter_next, dot, roots},
    engine::frame_at,
    project::{Bus, Clip, Project, Setting, TidePoint, Track, WarpLink, parse_tuned_notes},
    rigs::{MAX_WRITTEN_E8_BARS, append_named_fx, clip_end, device, e8_device},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackRole {
    Bass,
    Drums,
    Lead,
    Pad,
    Texture,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BridgeProfile {
    pub contact: f64,
    pub felt_release: f64,
    pub wear: f64,
    pub saturate_2to1: f64,
    pub material: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormAlgo {
    Lull,
    Coxeter,
    Handoff,
    Hocket,
    Arch,
    Branch,
    Breath,
    Stasis,
    Triplet,
    Cliff,
    Pump,
    Ostinato,
    Heal,
    TwoClock,
    Dub,
    Interlock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongKitEssence {
    pub home_root: RootId,
    pub turing: f64,
    pub chimera: f64,
    pub bridge: BridgeProfile,
    pub target_light: f64,
    /// Bass, drums, lead, pad, texture.
    pub role_depths: [f64; 5],
    pub form_algo: FormAlgo,
}

// Root, Turing/Chimera, contact/release/wear/transfer, material, light and depths.
macro_rules! essence {
    ($root:literal, $t:literal/$c:literal, $contact:literal/$felt:literal/$wear:literal/$transfer:literal $material:literal,
     $light:literal, $bass:literal/$drums:literal/$lead:literal/$pad:literal/$texture:literal, $form:ident) => {
        SongKitEssence {
            home_root: RootId::new($root).unwrap(),
            turing: $t as f64 / 100.0,
            chimera: $c as f64 / 100.0,
            bridge: BridgeProfile {
                contact: $contact as f64 / 100.0,
                felt_release: $felt as f64 / 100.0,
                wear: $wear as f64 / 100.0,
                saturate_2to1: $transfer as f64 / 100.0,
                material: $material,
            },
            target_light: $light as f64 / 100.0,
            role_depths: [
                $bass as f64 / 100.0,
                $drums as f64 / 100.0,
                $lead as f64 / 100.0,
                $pad as f64 / 100.0,
                $texture as f64 / 100.0,
            ],
            form_algo: FormAlgo::$form,
        }
    };
}

pub const SONGKIT_ESSENCES: [SongKitEssence; 16] = [
    essence!(15, 20/78, 12/78/22/30 "water", 65, 82/56/15/48/65, Lull),
    essence!(1, 90/48, 90/85/18/66 "bone", 76, 62/20/12/54/70, Coxeter),
    essence!(128, 65/90, 42/76/38/54 "spring", 48, 75/48/35/55/28, Handoff),
    essence!(13, 43/65, 40/68/26/36 "wood", 83, 65/25/22/40/50, Hocket),
    essence!(118, 12/86, 14/88/30/92 "wood", 42, 90/65/20/50/78, Arch),
    essence!(121, 36/66, 72/49/45/64 "spring", 63, 70/50/12/55/68, Branch),
    essence!(6, 16/34, 10/24/16/18 "water", 46, 38/65/16/72/80, Breath),
    essence!(52, 2/12, 82/96/65/8 "wood", 10, 86/72/42/82/90, Stasis),
    essence!(30, 64/57, 28/60/20/50 "glass", 80, 92/52/12/48/66, Triplet),
    essence!(12, 76/22, 94/18/78/82 "bone", 28, 65/24/14/66/75, Cliff),
    essence!(39, 47/72, 65/72/18/56 "glass", 90, 91/35/8/52/68, Pump),
    essence!(76, 18/82, 68/40/41/31 "wood", 62, 68/40/20/54/70, Ostinato),
    essence!(85, 54/46, 34/74/64/26 "wood", 40, 78/42/30/55/72, Heal),
    essence!(54, 28/52, 22/64/32/24 "bone", 47, 67/35/80/58/70, TwoClock),
    essence!(119, 34/60, 38/20/52/70 "water", 38, 75/45/34/62/80, Dub),
    essence!(147, 74/38, 81/31/18/54 "wood", 53, 78/27/19/68/62, Interlock),
];

pub fn songkit_essence(id: SongKitId) -> &'static SongKitEssence {
    &SONGKIT_ESSENCES[SongKitId::ALL.iter().position(|&kit| kit == id).unwrap()]
}

pub fn infer_track_role(track: &Track, role_override: Option<TrackRole>) -> TrackRole {
    infer_role(track, role_override, None)
}

fn infer_role(
    track: &Track,
    role_override: Option<TrackRole>,
    interlock_name: Option<&str>,
) -> TrackRole {
    use TrackRole::*;
    if let Some(role) = role_override {
        return role;
    }
    let instrument = track.instrument.as_ref();
    let kind = instrument.map_or("", |inst| inst.kind.as_str());
    if matches!(kind, "kit" | "drums" | "kala") {
        return Drums;
    }
    if kind == "sub808" {
        return Bass;
    }
    let bass_guitar = kind == "guitar"
        && match instrument.and_then(|d| d.params.get("style")) {
            Some(Setting::Choice(style)) => style == "warm_bass",
            Some(Setting::Number(2.0)) => true,
            _ => false,
        };
    let recorded = !track.clips.is_empty()
        && track
            .clips
            .iter()
            .all(|clip| matches!(clip, Clip::Audio(_)));
    if recorded && let Some(name) = interlock_name {
        let name = name.to_ascii_lowercase();
        if kind == "guitar" || name.contains("gitaar") || name.contains("guitar") {
            let named_bass = name.contains("bass")
                || name.contains("basgitaar")
                || name.split(['_', '-']).any(|word| word == "bas");
            return if bass_guitar || named_bass {
                Bass
            } else {
                Lead
            };
        }
    }
    if kind == "texture" || recorded {
        return Texture;
    }
    if bass_guitar {
        return Bass;
    }
    let (total, count) = track
        .clips
        .iter()
        .filter_map(|clip| {
            if let Clip::Notes(c) = clip {
                parse_tuned_notes(&c.notes).ok()
            } else {
                None
            }
        })
        .flatten()
        .fold((0u64, 0u64), |(sum, count), n| {
            (sum + u64::from(n.pitch), count + 1)
        });
    if count > 0 && total < 52 * count {
        Bass
    } else if matches!(kind, "guitar" | "bansuri") || (count > 0 && total >= 64 * count) {
        Lead
    } else {
        Pad
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResonanceBlend {
    Root(RootId),
    Neighbor {
        root: RootId,
        target_root: RootId,
        morph: f64,
    },
    Exchange {
        root: RootId,
        opposite: RootId,
        alternate_share: f64,
    },
}

impl ResonanceBlend {
    pub fn root(self) -> RootId {
        match self {
            Self::Root(root) | Self::Neighbor { root, .. } | Self::Exchange { root, .. } => root,
        }
    }

    pub fn root_at_bar(self, bar: usize) -> RootId {
        match self {
            Self::Exchange {
                root,
                opposite,
                alternate_share: q,
            } => {
                let k = bar as f64;
                let source = if ((k + 1.0) * q).floor() > (k * q).floor() {
                    opposite
                } else {
                    root
                };
                (0..bar % 30).fold(source, |r, _| coxeter_next(r))
            }
            _ => self.root(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EssencePlan {
    pub genome: ResonanceBlend,
    pub turing: f64,
    pub chimera: f64,
    pub bridge: BridgeProfile,
    pub target_light: f64,
    pub role_depths: [f64; 5],
    pub form_algo: FormAlgo,
}

fn collide(a: RootId, b: RootId, q: f64) -> ResonanceBlend {
    match dot(a, b) {
        -2 => ResonanceBlend::Exchange {
            root: a,
            opposite: b,
            alternate_share: q,
        },
        -1 => ResonanceBlend::Root(cadence_resolve(a, b).expect("dot -1 is an E8 cadence")),
        0 => {
            let a = a.coords_doubled();
            let b = b.coords_doubled();
            let splice: [i8; 8] = std::array::from_fn(|i| {
                if matches!(i, 0 | 1 | 3 | 6) {
                    a[i]
                } else {
                    b[i]
                }
            });
            ResonanceBlend::Root(
                roots()
                    .min_by_key(|r| {
                        let distance: i32 = r
                            .coords_doubled()
                            .iter()
                            .zip(splice)
                            .map(|(&x, y)| (i32::from(x) - i32::from(y)).pow(2))
                            .sum();
                        (distance, r.get())
                    })
                    .expect("nonempty E8 root set"),
            )
        }
        1 => ResonanceBlend::Neighbor {
            root: a,
            target_root: b,
            morph: q,
        },
        2 => ResonanceBlend::Root(a),
        _ => unreachable!("E8 dot outside -2..=2"),
    }
}

/// Normalize positive weights and process constituents by descending share.
/// Catalog order breaks ties, making the same weighted set order-independent.
pub fn blend_essences(slots: &[(SongKitId, f64)]) -> Result<EssencePlan, String> {
    if slots.is_empty() || slots.len() > 3 || slots.iter().any(|(_, w)| !w.is_finite() || *w < 0.0)
    {
        return Err("Choose one to three Songkit essences with finite nonnegative weights".into());
    }
    let scale = slots.iter().map(|(_, w)| *w).fold(0.0, f64::max);
    if scale == 0.0 {
        return Err("At least one Songkit weight must be positive".into());
    }
    let mut rows: Vec<_> = SongKitId::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(i, kit)| {
            let mut weights: Vec<_> = slots
                .iter()
                .filter(|(id, _)| *id == kit)
                .map(|(_, w)| *w / scale)
                .collect();
            weights.sort_by(f64::total_cmp);
            let w = weights.into_iter().sum::<f64>();
            (w > 0.0).then_some((i, SONGKIT_ESSENCES[i], w))
        })
        .collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    let (_, dominant, mut weight) = rows[0];
    let mut genome = ResonanceBlend::Root(dominant.home_root);
    for &(_, essence, w) in &rows[1..] {
        weight += w;
        genome = collide(genome.root(), essence.home_root, w / weight);
    }
    let mean = |field: fn(SongKitEssence) -> f64| {
        rows.iter()
            .map(|(_, e, w)| field(*e) * w / weight)
            .sum::<f64>()
            .clamp(0.0, 1.0)
    };
    let release = if rows.len() == 1 {
        dominant.bridge.felt_release
    } else {
        let total: f64 = rows[1..].iter().map(|&(_, _, w)| w).sum();
        rows[1..]
            .iter()
            .map(|&(_, e, w)| e.bridge.felt_release * w / total)
            .sum()
    };
    Ok(EssencePlan {
        genome,
        turing: mean(|e| e.turing),
        chimera: mean(|e| e.chimera),
        bridge: BridgeProfile {
            felt_release: release.clamp(0.0, 1.0),
            wear: mean(|e| e.bridge.wear),
            saturate_2to1: mean(|e| e.bridge.saturate_2to1),
            ..dominant.bridge
        },
        target_light: mean(|e| e.target_light),
        role_depths: std::array::from_fn(|i| {
            rows.iter()
                .map(|(_, e, w)| e.role_depths[i] * w / weight)
                .sum::<f64>()
                .clamp(0.0, 1.0)
        }),
        form_algo: dominant.form_algo,
    })
}

fn number(value: f64) -> Setting {
    Setting::Number(value)
}

fn value_at(points: &[(u64, &Setting)], frame: u64, base: f64, discrete: bool) -> f64 {
    let index = points.partition_point(|(t, _)| *t <= frame);
    let Some((left, value)) = index.checked_sub(1).and_then(|i| points.get(i)) else {
        return base;
    };
    let value = match **value {
        Setting::Number(n) => n,
        Setting::Switch(b) => f64::from(b),
        _ => base,
    };
    if !discrete && let Some(&(right, Setting::Number(end))) = points.get(index) {
        return value + (end - value) * (frame - left) as f64 / (right - left) as f64;
    }
    value
}

fn frame_lane(points: &[(f64, Setting)], tempo: f64) -> Vec<(u64, &Setting)> {
    points
        .iter()
        .map(|(beat, value)| (frame_at(*beat, tempo), value))
        .collect()
}

fn layer_lane(
    track: &mut Track,
    key: &str,
    base: f64,
    shape: &[(f64, Setting)],
    discrete: bool,
    tempo: f64,
    combine: impl Fn(f64, f64) -> f64,
) {
    let lane = track.automation.entry(key.into()).or_default();
    let existing = frame_lane(lane, tempo);
    let overlay = frame_lane(shape, tempo);
    let mut beats: BTreeMap<_, _> = lane
        .iter()
        .chain(shape)
        .map(|&(beat, _)| (frame_at(beat, tempo), beat))
        .collect();
    if !discrete {
        // Before its first point each lane holds its static value. Preserve that
        // edge when the other lane supplies an earlier interpolation point.
        for points in [&existing, &overlay] {
            if let Some(&(first, _)) = points.first()
                && let Some(before) = first.checked_sub(1)
                && beats
                    .first_key_value()
                    .is_some_and(|(&frame, _)| frame < first)
            {
                let beat = before as f64 / (60.0 * f64::from(SAMPLE_RATE) / tempo);
                if frame_at(beat, tempo) == before {
                    beats.entry(before).or_insert(beat);
                }
            }
        }
    }
    *lane = beats
        .into_iter()
        .map(|(frame, beat)| {
            (
                beat,
                number(combine(
                    value_at(&existing, frame, base, discrete),
                    value_at(&overlay, frame, 0.0, discrete),
                )),
            )
        })
        .collect();
}

struct Form {
    algo: FormAlgo,
    strength: f64,
    beat_per_frame: f64,
    bar: f64,
    tempo: f64,
}

impl Form {
    // The relay's four-bar timings are expressed in quarter-note beats.
    fn beat(&self, beat: f64) -> f64 {
        beat * self.bar / 4.0
    }

    fn gain(&self, track: &mut Track, points: &[(f64, f64)]) {
        let shape = points
            .iter()
            .map(|&(t, db)| (t, number(db * self.strength)))
            .collect::<Vec<_>>();
        layer_lane(
            track,
            "gain_db",
            track.gain_db,
            &shape,
            false,
            self.tempo,
            |base, extra| (base + extra).clamp(-96.0, 24.0),
        );
    }

    fn edge(&self, beat: f64) -> f64 {
        (beat - self.beat_per_frame).max(0.0)
    }

    fn gate(&self, track: &mut Track, start: f64, end: f64) {
        if self.strength == 1.0 {
            layer_lane(
                track,
                "mute",
                f64::from(track.mute),
                &[(start, number(1.0)), (end, number(0.0))],
                true,
                self.tempo,
                f64::max,
            );
        } else {
            let mut shape = Vec::with_capacity(4);
            if start > 0.0 {
                shape.push((self.edge(start), 0.0));
            }
            shape.extend([(start, -72.0), (self.edge(end), -72.0), (end, 0.0)]);
            self.gain(track, &shape);
        }
    }

    fn shift(&self, track: &mut Track, ms: f64) {
        let delta = ms * self.tempo * self.strength / 60_000.0;
        for clip in &mut track.clips {
            let t = match clip {
                Clip::Audio(c) => &mut c.start_beats,
                Clip::Notes(c) => &mut c.start_beats,
            };
            *t = (*t + delta).max(0.0);
        }
    }

    fn delay(&self, track: &mut Track, beats: f64, mix: f64, extra: &[(&str, f64)]) -> String {
        let mut fx = device(
            "delay",
            &[("time_beats", beats), ("mix", mix * self.strength)],
            &[],
        );
        fx.params
            .extend(extra.iter().map(|&(k, v)| (k.to_owned(), number(v))));
        append_named_fx(&mut track.fx, fx)
    }

    fn mix_lane(&self, track: &mut Track, name: &str, points: &[(f64, f64)]) {
        track.automation.insert(
            format!("fx.{name}.mix"),
            points
                .iter()
                .map(|&(beat, v)| (self.beat(beat), number(v * self.strength)))
                .collect(),
        );
    }

    fn apply(&self, track: &mut Track, role: TrackRole, i: usize) {
        use FormAlgo::*;
        use TrackRole::*;
        let lead = role == Lead;
        let b = |beat| self.beat(beat);
        match self.algo {
            Lull => {
                let db = if lead { -3.0 } else { 3.0 };
                self.gain(
                    track,
                    &[
                        (self.edge(b(8.0)), 0.0),
                        (b(8.0), db),
                        (self.edge(b(12.0)), db),
                        (b(12.0), 0.0),
                    ],
                );
                if lead {
                    self.shift(track, 12.0);
                }
            }
            Interlock => {
                let meeting = discipline::MEETING;
                if matches!(role, Lead | Bass | Drums) {
                    // Existing notes stay intact. Alternate the accent periods so
                    // two parts meet again after 42 sixteenths.
                    let period = if i.is_multiple_of(2) { 1.5 } else { 1.75 };
                    let end = clip_end(track);
                    let mut accents = Vec::new();
                    for cycle in 0..(end / period).ceil() as usize {
                        let beat = cycle as f64 * period;
                        accents.extend([
                            (beat, 0.0),
                            (beat + 0.18, -4.5),
                            (beat + period - 0.06, -4.5),
                        ]);
                    }
                    if !accents.is_empty() {
                        self.gain(track, &accents);
                    }
                    if lead {
                        append_named_fx(&mut track.fx, discipline::memory(self.strength));
                    }
                } else {
                    let end = clip_end(track);
                    let bloom = ((end * 2.0 / 3.0 / meeting).round() * meeting).min(end * 0.8);
                    if bloom > self.beat_per_frame {
                        self.gain(
                            track,
                            &[(0.0, -13.0), (self.edge(bloom), -13.0), (bloom, 0.0)],
                        );
                    }
                }
            }
            Coxeter => self.gate(track, b(3.75), b(4.0)),
            Handoff if i < 2 => {
                let db = if i == 0 { [0.0, -6.0] } else { [-6.0, 0.0] };
                self.gain(track, &[(b(4.0), db[0]), (b(8.0), db[1])]);
            }
            Hocket if !i.is_multiple_of(4) => self.gate(track, 0.0, self.bar * (i % 4) as f64),
            Arch => {
                self.gain(
                    track,
                    &[
                        (0.0, -18.0),
                        (self.edge(b(9.92)), 0.0),
                        (b(9.92), 0.0),
                        (b(10.42), -4.0),
                    ],
                );
                self.gate(track, b(9.92), b(10.42));
            }
            Branch if lead => {
                append_named_fx(
                    &mut track.fx,
                    device(
                        "reverb",
                        &[
                            ("shimmer", 0.45 * self.strength),
                            ("mix", 0.25 * self.strength),
                        ],
                        &[],
                    ),
                );
                self.gain(track, &[(b(12.0), 0.0), (b(16.0), -12.0)]);
            }
            Breath if lead => {
                self.gate(track, b(6.2), b(10.0));
                self.gate(track, b(13.0), b(16.0));
            }
            Breath if role == Bass => self.gain(
                track,
                &[
                    (self.edge(b(6.2)), 0.0),
                    (b(6.2), 3.0),
                    (self.edge(b(10.0)), 3.0),
                    (b(10.0), 0.0),
                ],
            ),
            Stasis => {
                self.gain(track, &[(0.0, -12.0)]);
                self.gate(track, b(12.0), b(16.0));
            }
            Triplet if lead => {
                self.delay(track, 1.0 / 3.0, 0.26, &[]);
            }
            Cliff => self.gain(
                track,
                &[(0.0, -12.0), (self.edge(b(8.0)), -12.0), (b(8.0), 12.0)],
            ),
            Pump if matches!(role, Bass | Drums) => {
                if role == Bass {
                    let mut points = Vec::with_capacity(24);
                    for beat in 0..12 {
                        points.extend([
                            (b(f64::from(beat)), -6.0),
                            (self.edge(b(f64::from(beat + 1))), 0.0),
                        ]);
                    }
                    self.gain(track, &points);
                }
                self.gate(track, b(12.0), b(13.0));
            }
            Ostinato if lead => {
                self.delay(track, 0.5, 0.32, &[("ping_pong", 1.0)]);
            }
            TwoClock => {
                if role == Bass {
                    self.shift(track, 25.0);
                }
                if lead {
                    let name = self.delay(track, 0.75, 0.0, &[]);
                    self.mix_lane(
                        track,
                        &name,
                        &[
                            (0.0, 0.0),
                            (7.0 - self.beat_per_frame * 4.0 / self.bar, 0.0),
                            (7.0, 0.40),
                            (8.0 - self.beat_per_frame * 4.0 / self.bar, 0.40),
                            (8.0, 0.0),
                        ],
                    );
                }
            }
            Dub if lead => {
                let name = self.delay(track, 0.75, 0.30, &[("feedback", 0.72)]);
                let edge = self.beat_per_frame * 4.0 / self.bar;
                self.mix_lane(
                    track,
                    &name,
                    &[
                        (0.0, 0.30),
                        (7.75 - edge, 0.30),
                        (7.75, 1.0),
                        (10.0 - edge, 1.0),
                        (10.0, 0.30),
                    ],
                );
            }
            _ => {}
        }
    }
}

fn overlay_tide(
    project: &mut Project,
    points: &[(f64, f64, bool)],
    strength: f64,
    beat_per_frame: f64,
) {
    let mut tide: BTreeMap<_, _> = project
        .tide
        .iter()
        .cloned()
        .map(|p| ((p.beat / beat_per_frame).round() as u64, p))
        .collect();
    for &(beat, target, snap) in points {
        let current = crate::project::tide_value(&project.tide, beat);
        tide.insert(
            (beat / beat_per_frame).round() as u64,
            TidePoint {
                beat,
                value: current * (1.0 - strength) + target * strength,
                snap,
            },
        );
    }
    project.tide = tide.into_values().collect();
}

/// Apply an essence to the existing material as an independently editable project.
pub fn drape_songkit_essence(
    project: &Project,
    plan: &EssencePlan,
    strength: f64,
    overrides: &BTreeMap<String, TrackRole>,
) -> Result<Project, String> {
    drape_essence(project, plan, strength, overrides, None)
}

pub(crate) fn drape_crafted_essence(
    project: &Project,
    track: &str,
    kit: SongKitId,
    role: TrackRole,
    root: Option<RootId>,
) -> Result<Project, String> {
    let mut plan = blend_essences(&[(kit, 1.0)])?;
    if let Some(root) = root {
        plan.genome = ResonanceBlend::Root(root);
    }
    drape_essence(
        project,
        &plan,
        0.72,
        &BTreeMap::from([(track.to_owned(), role)]),
        Some((track, root.is_some())),
    )
}

fn drape_essence(
    project: &Project,
    plan: &EssencePlan,
    strength: f64,
    overrides: &BTreeMap<String, TrackRole>,
    crafted: Option<(&str, bool)>,
) -> Result<Project, String> {
    if !(0.0..=1.0).contains(&strength) {
        return Err("Essence strength must be between 0 and 1".into());
    }
    if strength == 0.0 {
        return Ok(project.clone());
    }
    project.validate()?;
    let mut out = project.clone();
    let bar = project.beats_per_bar();
    let beat_per_frame = project.tempo_bpm / (60.0 * f64::from(SAMPLE_RATE));
    let form = Form {
        algo: plan.form_algo,
        strength,
        beat_per_frame,
        bar,
        tempo: project.tempo_bpm,
    };
    let exchange = matches!(plan.genome, ResonanceBlend::Exchange { .. });
    let resonance = crafted.is_none_or(|(_, enabled)| enabled);
    let writes_roots = resonance && (form.algo == FormAlgo::Coxeter || exchange);
    let end = if writes_roots || form.algo == FormAlgo::Interlock {
        project
            .tracks
            .iter()
            .filter(|(name, _)| crafted.is_none_or(|(target, _)| name.as_str() == target))
            .map(|(_, track)| clip_end(track))
            .chain(
                project
                    .sections
                    .values()
                    .filter(|_| crafted.is_none())
                    .map(|s| s.start_beats + s.length_beats),
            )
            .fold(0.0, f64::max)
    } else {
        0.0
    };
    // These lanes follow sixteenths independently of the project's meter.
    let max_interlock_beats = MAX_WRITTEN_E8_BARS * 4;
    if form.algo == FormAlgo::Interlock && end > max_interlock_beats as f64 {
        return Err(format!(
            "An editable interlock supports up to {max_interlock_beats} beats"
        ));
    }
    let root_lane = if writes_roots {
        let bars = ((end / bar).ceil() as usize).max(4);
        if bars > MAX_WRITTEN_E8_BARS {
            return Err(format!(
                "An editable E8 root lane supports up to {MAX_WRITTEN_E8_BARS} bars"
            ));
        }
        let mut root = plan.genome.root();
        Some(
            (0..bars)
                .map(|k| {
                    let step = if exchange {
                        plan.genome.root_at_bar(k)
                    } else {
                        root
                    };
                    root = coxeter_next(root);
                    (k as f64 * bar, number(f64::from(step.get())))
                })
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let toward = |before, target| before * (1.0 - strength) + target * strength;
    if crafted.is_none() || out.order.len() == 1 {
        out.light = toward(out.light, plan.target_light);
    }
    let mut interlocking_leads = Vec::new();
    for (i, name) in out
        .order
        .iter()
        .filter(|name| crafted.is_none_or(|(target, _)| name.as_str() == target))
        .enumerate()
    {
        let track = out.tracks.get_mut(name).expect("validated track order");
        let role = infer_role(
            track,
            overrides.get(name).copied(),
            (form.algo == FormAlgo::Interlock).then_some(name.as_str()),
        );
        let depth = track.depth.unwrap_or(0.0);
        track.depth = Some(toward(depth, plan.role_depths[role as usize]));
        if resonance {
            let mut e8 = e8_device(plan.genome.root(), plan.turing, plan.chimera);
            e8.params.insert("mix".into(), number(0.55 * strength));
            e8.params.insert("drift".into(), number(0.0));
            if let ResonanceBlend::Neighbor {
                target_root, morph, ..
            } = plan.genome
            {
                e8.params
                    .insert("target_root".into(), number(f64::from(target_root.get())));
                e8.params.insert("morph".into(), number(morph));
            }
            let e8_name = append_named_fx(&mut track.fx, e8);
            if let Some(lane) = &root_lane {
                track
                    .automation
                    .insert(format!("fx.{e8_name}.root"), lane.clone());
            }
        }
        let bridge = plan.bridge;
        append_named_fx(
            &mut track.fx,
            device(
                "bridge",
                &[
                    ("mix", 0.34 * strength),
                    ("contact", bridge.contact),
                    ("felt_release", bridge.felt_release),
                    ("wear", bridge.wear),
                    ("saturate_2to1", bridge.saturate_2to1),
                ],
                &[("material", bridge.material)],
            ),
        );
        let player = match (form.algo, role) {
            (FormAlgo::Interlock, TrackRole::Lead) => {
                interlocking_leads.push(name.clone());
                interlocking_leads.len() - 1
            }
            (FormAlgo::Interlock, TrackRole::Bass) => 1,
            _ => i,
        };
        form.apply(track, role, player);
    }
    if form.algo == FormAlgo::Interlock && (crafted.is_none() || out.order.len() == 1) {
        let meeting = discipline::MEETING;
        let mut cuts = vec![(0.0, 0.13, false)];
        for i in 1..=(end / meeting).floor() as usize {
            cuts.push((
                i as f64 * meeting,
                if i % 2 == 1 { 0.91 } else { 0.13 },
                true,
            ));
        }
        overlay_tide(&mut out, &cuts, strength, beat_per_frame);
        out.warp = toward(out.warp, 0.24);
    }
    match form.algo {
        FormAlgo::Handoff | FormAlgo::Interlock if crafted.is_none() => {
            let players = if interlocking_leads.len() >= 2 {
                &interlocking_leads
            } else {
                &out.order
            };
            if let [from, to, ..] = players.as_slice() {
                if let Some(link) = out
                    .links
                    .iter_mut()
                    .find(|l| l.from == *from && l.to == *to)
                {
                    link.sound_warp = toward(link.sound_warp, 1.0);
                } else {
                    out.links.push(WarpLink {
                        from: from.clone(),
                        to: to.clone(),
                        sound_warp: strength,
                        ..Default::default()
                    });
                }
            }
        }
        FormAlgo::Arch if crafted.is_none() || out.order.len() == 1 => overlay_tide(
            &mut out,
            &[(0.0, 0.0, false), (form.beat(9.92), 1.0, false)],
            strength,
            beat_per_frame,
        ),
        FormAlgo::Cliff if crafted.is_none() || out.order.len() == 1 => overlay_tide(
            &mut out,
            &[(0.0, 0.2, false), (form.beat(8.0), 0.9, true)],
            strength,
            beat_per_frame,
        ),
        FormAlgo::Heal if !out.order.is_empty() => {
            let name = (1..)
                .map(|i| {
                    if i == 1 {
                        "essence_ghost".to_owned()
                    } else {
                        format!("essence_ghost_{i}")
                    }
                })
                .find(|name| !out.returns.contains_key(name))
                .expect("a finite project has an available name");
            let delay = || {
                device(
                    "delay",
                    &[("time_beats", 2.0), ("mix", 1.0), ("feedback", 0.0)],
                    &[],
                )
            };
            let mut fx = Vec::new();
            append_named_fx(&mut fx, delay());
            append_named_fx(&mut fx, delay());
            append_named_fx(&mut fx, device("filter", &[("cutoff_hz", 2400.0)], &[]));
            out.return_order = out.ordered_returns().cloned().collect();
            out.return_order.push(name.clone());
            out.returns.insert(
                name.clone(),
                Bus {
                    fx,
                    ..Default::default()
                },
            );
            for (_, track) in out
                .tracks
                .iter_mut()
                .filter(|(name, _)| crafted.is_none_or(|(target, _)| name.as_str() == target))
            {
                track
                    .sends
                    .insert(name.clone(), (-12.0 + 20.0 * strength.log10()).max(-96.0));
            }
        }
        _ => {}
    }
    out.validate()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use std::path::Path;

    fn bare() -> Project {
        Project::parse(
            r#"
tempo_bpm = 240
order = ["lead"]
[sounds.keep]
file = "sounds/glass.wav"
[tracks.lead.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 1, release_ms = 80 }
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 16
loop_beats = 2
notes = '''
0 E4+7c 0.55 .72
0.75 G4 0.4 .6
1.25 C5 0.5 .64
'''
"#,
        )
        .unwrap()
    }

    #[test]
    fn mute_overlay_keeps_an_existing_mute_on_the_gate_end_frame() {
        let mut project = bare();
        project.tempo_bpm = 120.0;
        project
            .tracks
            .get_mut("lead")
            .unwrap()
            .automation
            .insert("mute".into(), vec![(4.000001, Setting::Switch(true))]);
        let plan = blend_essences(&[(SongKitId::InfectedMushroom, 1.0)]).unwrap();
        let project = drape_songkit_essence(&project, &plan, 1.0, &BTreeMap::new()).unwrap();
        let lane = frame_lane(
            &project.tracks["lead"].automation["mute"],
            project.tempo_bpm,
        );
        assert_eq!(value_at(&lane, 89_999, 0.0, true), 0.0);
        assert_eq!(value_at(&lane, 90_000, 0.0, true), 1.0);
        assert_eq!(value_at(&lane, 96_000, 0.0, true), 1.0);
        assert_eq!(value_at(&lane, 192_000, 0.0, true), 1.0);
    }

    #[test]
    fn continuous_overlay_preserves_the_static_gain_until_the_first_jump() {
        let mut track = Track {
            gain_db: -96.0,
            ..Default::default()
        };
        track
            .automation
            .insert("gain_db".into(), vec![(8.0, number(0.0))]);
        let form = Form {
            algo: FormAlgo::Stasis,
            strength: 1.0,
            beat_per_frame: 1.0 / 24_000.0,
            bar: 4.0,
            tempo: 120.0,
        };
        form.apply(&mut track, TrackRole::Lead, 0);
        let lane = frame_lane(&track.automation["gain_db"], form.tempo);
        for frame in [0, 96_000, 191_999] {
            assert_eq!(value_at(&lane, frame, track.gain_db, false), -96.0);
        }
        assert_eq!(value_at(&lane, 192_000, track.gain_db, false), -12.0);
    }

    #[test]
    fn all_essences_are_distinct_preserve_material_and_change_a_four_bar_render() {
        let original = bare();
        let text = original.to_text().unwrap();
        let dir = &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let frames = 4 * SAMPLE_RATE as usize;
        let mut dry = vec![[0.0; 2]; frames];
        let assets = crate::Assets::load(&original, dir).unwrap();
        Engine::with_assets(&original, &assets, None)
            .unwrap()
            .render(&mut dry);
        let norm = dry
            .iter()
            .flatten()
            .map(|x| f64::from(*x).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!(norm > 1.0);
        let mut wet = vec![[0.0; 2]; frames];
        let signatures = SongKitId::ALL.map(|id| {
            let essence = songkit_essence(id);
            (essence.home_root, essence.bridge, essence.form_algo)
        });
        for (i, signature) in signatures.iter().enumerate() {
            assert!(!signatures[..i].contains(signature));
        }
        for id in SongKitId::ALL {
            let plan = blend_essences(&[(id, 1.0)]).unwrap();
            let zero = drape_songkit_essence(&original, &plan, 0.0, &BTreeMap::new()).unwrap();
            assert_eq!(zero, original, "{id:?}");
            assert_eq!(
                zero.to_text().unwrap().as_bytes(),
                text.as_bytes(),
                "{id:?}"
            );
            for strength in [0.001, 0.25, 0.50, 0.75, 1.0] {
                let next =
                    drape_songkit_essence(&original, &plan, strength, &BTreeMap::new()).unwrap();
                assert_eq!(next.sounds, original.sounds, "{id:?} at {strength}");
                assert_eq!(next.order, original.order, "{id:?}");
                let [Clip::Notes(before)] = original.tracks["lead"].clips.as_slice() else {
                    panic!("fixture")
                };
                let [Clip::Notes(after)] = next.tracks["lead"].clips.as_slice() else {
                    panic!("{id:?} replaced notes")
                };
                assert_eq!(
                    after.notes.as_bytes(),
                    before.notes.as_bytes(),
                    "{id:?} at {strength}"
                );
                assert_eq!(after.loop_beats, before.loop_beats);
                if strength == 1.0 {
                    assert_eq!(next.light, songkit_essence(id).target_light);
                    assert_eq!(
                        next.tracks["lead"].depth,
                        Some(songkit_essence(id).role_depths[TrackRole::Lead as usize])
                    );
                    Engine::with_assets(&next, &assets, None)
                        .unwrap()
                        .render(&mut wet);
                    assert!(wet.iter().flatten().all(|x| x.is_finite()), "{id:?}");
                    let ratio = wet
                        .iter()
                        .flatten()
                        .zip(dry.iter().flatten())
                        .map(|(w, d)| f64::from(w - d).powi(2))
                        .sum::<f64>()
                        .sqrt()
                        / norm;
                    assert!(ratio > 0.05, "{id:?}: relative RMS {ratio}");
                }
            }
        }
    }

    #[test]
    fn blending_resolves_all_five_exact_root_relations() {
        let mut seen = [false; 5];
        for a in SongKitId::ALL {
            for b in SongKitId::ALL {
                let original = songkit_essence(a).home_root;
                let second = songkit_essence(b).home_root;
                let relation = dot(original, second);
                seen[(relation + 2) as usize] = true;
                let plan = blend_essences(&[(a, 3.0), (b, 1.0)]).unwrap();
                match relation {
                    -2 => {
                        assert_eq!(
                            plan.genome,
                            ResonanceBlend::Exchange {
                                root: original,
                                opposite: second,
                                alternate_share: 0.25
                            }
                        );
                        assert_eq!(plan.genome.root_at_bar(0), original);
                        assert_eq!(plan.genome.root_at_bar(1), coxeter_next(original));
                        assert_eq!(
                            plan.genome.root_at_bar(3),
                            (0..3).fold(second, |r, _| coxeter_next(r))
                        );
                    }
                    -1 => assert_eq!(
                        plan.genome.root(),
                        cadence_resolve(original, second).unwrap()
                    ),
                    0 => {
                        let x = original.coords_doubled();
                        let y = second.coords_doubled();
                        let query = [x[0], x[1], y[2], x[3], y[4], y[5], x[6], y[7]];
                        let cost = |id: RootId| {
                            let sq: i32 = query
                                .iter()
                                .zip(id.coords_doubled())
                                .map(|(&q, v)| (i32::from(q) - i32::from(v)).pow(2))
                                .sum();
                            (sq, id.get())
                        };
                        assert!(roots().all(|r| cost(plan.genome.root()) <= cost(r)));
                    }
                    1 => assert_eq!(
                        plan.genome,
                        ResonanceBlend::Neighbor {
                            root: original,
                            target_root: second,
                            morph: 0.25
                        }
                    ),
                    2 => assert_eq!(plan.genome, ResonanceBlend::Root(original)),
                    _ => unreachable!(),
                }
            }
        }
        assert_eq!(seen, [true; 5]);
    }

    #[test]
    fn three_way_blend_is_invariant_under_all_permutations() {
        for weights in [[1.0, 1.0, 1.0], [3.0, 2.0, 1.0]] {
            let picks = [
                (SongKitId::CannonsHurricane, weights[0]),
                (SongKitId::NirvanaKurt, weights[1]),
                (SongKitId::AviciiHooks, weights[2]),
            ];
            let reference = blend_essences(&picks).unwrap();
            for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
                assert_eq!(blend_essences(&order.map(|i| picks[i])).unwrap(), reference);
            }
        }
        assert!(blend_essences(&[]).is_err());
        assert!(blend_essences(&[(SongKitId::AviciiHooks, f64::NAN)]).is_err());
    }

    #[test]
    fn infer_roles_in_priority_order_and_overlay_existing_mutes() {
        use TrackRole::*;
        let track = &bare().tracks["lead"];
        assert_eq!(infer_track_role(track, None), Lead);
        assert_eq!(infer_track_role(track, Some(Drums)), Drums);
        let mut edited = track.clone();
        edited.instrument.as_mut().unwrap().kind = "kala".into();
        assert_eq!(infer_track_role(&edited, None), Drums);
        edited.instrument.as_mut().unwrap().kind = "sub808".into();
        assert_eq!(infer_track_role(&edited, None), Bass);
        edited.instrument.as_mut().unwrap().kind = "texture".into();
        assert_eq!(infer_track_role(&edited, None), Texture);
        let guitar = device("guitar", &[], &[("style", "warm_bass")]);
        edited.instrument = Some(guitar);
        assert_eq!(infer_track_role(&edited, None), Bass);
        edited.instrument = track.instrument.clone();
        edited.clips = vec![Clip::Notes(crate::project::NoteClip {
            notes: "0 B2 0.5 .7".into(),
            ..Default::default()
        })];
        assert_eq!(infer_track_role(&edited, None), Bass);
        let Clip::Notes(clip) = &mut edited.clips[0] else {
            unreachable!()
        };
        clip.notes = "0 C4 0.5 .7".into();
        assert_eq!(infer_track_role(&edited, None), Pad);
        let mut p = bare();
        p.tracks.get_mut("lead").unwrap().automation.insert(
            "mute".into(),
            vec![
                (2.0, Setting::Switch(true)),
                (3.8, Setting::Switch(false)),
                (5.0, Setting::Switch(true)),
            ],
        );
        let plan = blend_essences(&[(SongKitId::InfectedMushroom, 1.0)]).unwrap();
        let p = drape_songkit_essence(&p, &plan, 1.0, &BTreeMap::new()).unwrap();
        let lane = frame_lane(&p.tracks["lead"].automation["mute"], p.tempo_bpm);
        for (beat, expected) in [(2.1, 1.0), (3.9, 1.0), (4.0, 0.0), (5.2, 1.0)] {
            assert_eq!(
                value_at(&lane, frame_at(beat, p.tempo_bpm), 0.0, true),
                expected
            );
        }
    }
}
