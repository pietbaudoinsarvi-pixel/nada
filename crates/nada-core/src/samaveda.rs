//! Descending chant phrases, elastic melodic adaptation and breath-led time.
//! All editing happens on document data, outside playback.
mod ornament;
pub(crate) use ornament::OrnamentGate;
pub use ornament::{ChantSchool, PitchOrnament, yama_contour};

mod yoni;
pub use yoni::{AnchorKind, YoniAnchor, extract_yoni, uha_adapt};

use crate::{
    Project, SAMPLE_RATE,
    nada_yoga::parse_tonic_pc,
    project::{
        Clip, Device, MAX_WRITTEN_EVENTS, NoteClip, Setting, TidePoint, Track, TunedNote,
        parse_tuned_notes,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SamavikaraOp {
    Vikara,
    Vislesana,
    Vikarsana,
    Abhyasa,
    Virama,
    Stobha,
    Parvan,
}

impl SamavikaraOp {
    pub const ALL: [Self; 7] = [
        Self::Vikara,
        Self::Vislesana,
        Self::Vikarsana,
        Self::Abhyasa,
        Self::Virama,
        Self::Stobha,
        Self::Parvan,
    ];

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.slug() == s)
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Vikara => "vikara",
            Self::Vislesana => "vislesana",
            Self::Vikarsana => "vikarsana",
            Self::Abhyasa => "abhyasa",
            Self::Virama => "virama",
            Self::Stobha => "stobha",
            Self::Parvan => "parvan",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::Vikara => "Kleur de klinker donkerder",
            Self::Vislesana => "Open de lange toon",
            Self::Vikarsana => "Zak langzaam weg",
            Self::Abhyasa => "Echo vlak voor het slot",
            Self::Virama => "Houd de zin even in",
            Self::Stobha => "Zing door de pauze heen",
            Self::Parvan => "Tijd die ademt",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::Vikara => "Laat de middentonen iets lager en donkerder kleuren.",
            Self::Vislesana => "Breekt lange tonen open in twee of drie losse lettergrepen.",
            Self::Vikarsana => "Trekt de dragende toon op één adem langs lagere treden.",
            Self::Abhyasa => "Laat een kort motief vlak voor het slot zachter terugkomen.",
            Self::Virama => "Maakt midden in een lopende zin ruimte voor één stille adem.",
            Self::Stobha => "Legt een zacht zingend koor in de stiltes tussen je zinnen.",
            Self::Parvan => {
                "Geeft elke zin één adem. Korte, lange en uitgerekte tonen duren één, twee of drie tellen."
            }
        }
    }
}

fn height(n: &TunedNote) -> f32 {
    f32::from(n.pitch) * 100. + n.cents
}

fn set_height(n: &mut TunedNote, h: f32) {
    n.pitch = (h / 100.).round().clamp(0., 127.) as u8;
    n.cents = (h - f32::from(n.pitch) * 100.).clamp(-1200., 1200.);
}

/// Descend one active degree. Treat deviations within a syntonic comma as
/// intonation of the current degree, including ordinary equal-tempered input.
fn lower_step(h: f32, key: &str, school: ChantSchool) -> f32 {
    let tonic = f32::from(parse_tonic_pc(key)) * 100.;
    school
        .yamas()
        .iter()
        .map(|&y| {
            let base = tonic + y;
            base + ((h - base - 21.51) / 1200.).floor() * 1200.
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

fn pattern(clip: &NoteClip) -> f64 {
    clip.loop_beats.unwrap_or(clip.length_beats)
}

fn read_clip(clip: &NoteClip, bpm: f64) -> Result<Vec<TunedNote>, String> {
    let frames_per_beat = 60. * f64::from(SAMPLE_RATE) / bpm;
    let valid_duration = |length: f64| {
        length > 0.
            && (length * frames_per_beat).round() >= 1.
            && (clip.start_beats + length) * frames_per_beat < (1u64 << 53) as f64
    };
    if !(1.0..=999.).contains(&bpm)
        || !(0.0..).contains(&clip.start_beats)
        || !valid_duration(pattern(clip))
        || !valid_duration(clip.length_beats)
    {
        return Err("De snelheid en de lengte van de zin moeten positief zijn.".into());
    }
    let mut notes = parse_tuned_notes(&clip.notes)?;
    if notes.is_empty() {
        return Err("Deze zin heeft nog geen noten.".into());
    }
    let limit = pattern(clip);
    for n in &notes {
        let end = n.start_beats + n.length_beats;
        if end > limit + 4. * f64::EPSILON * limit.max(1.)
            || ((clip.start_beats + end) * frames_per_beat).round()
                <= ((clip.start_beats + n.start_beats) * frames_per_beat).round()
        {
            return Err("Een noot valt buiten deze zin of is te kort om te klinken.".into());
        }
    }
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    Ok(notes)
}

fn write_clip(clip: &mut NoteClip, notes: &mut [TunedNote], bpm: f64) -> Result<(), String> {
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let end = pattern(clip);
    let frame =
        |beat: f64| ((clip.start_beats + beat) * f64::from(SAMPLE_RATE) * 60. / bpm).round();
    for n in notes.iter_mut() {
        let tail = n.start_beats + n.length_beats;
        if tail > end + 1e-10 * end.max(1.) || frame(tail) <= frame(n.start_beats) {
            return Err("Deze zin is te kort voor deze beweging.".into());
        }
        n.length_beats = n.length_beats.min(end - n.start_beats);
    }
    clip.notes = notes
        .iter()
        .map(TunedNote::to_line)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(())
}

fn median_length(notes: &[TunedNote]) -> f64 {
    let mut lens = notes.iter().map(|n| n.length_beats).collect::<Vec<_>>();
    lens.sort_by(f64::total_cmp);
    (lens[lens.len() / 2] + lens[(lens.len() - 1) / 2]) * 0.5
}

fn split_long(notes: &[TunedNote], bpm: f64) -> Vec<TunedNote> {
    let median = median_length(notes);
    let air = 0.045 * bpm / 60.;
    let mut result = Vec::new();
    for n in notes {
        let fractions: &[f64] = if n.length_beats >= 2. * median {
            &[0.46, 0.29, 0.25]
        } else if n.length_beats >= 1.35 * median {
            &[0.55, 0.45]
        } else {
            &[1.]
        };
        let audible = n.length_beats - (fractions.len() - 1) as f64 * air;
        if audible <= air {
            result.push(*n);
            continue;
        }
        let mut start = n.start_beats;
        for (i, &fraction) in fractions.iter().enumerate() {
            let duration = audible * fraction;
            result.push(TunedNote {
                start_beats: start,
                length_beats: duration,
                velocity: n.velocity * [1., 0.88, 0.80][i],
                ..*n
            });
            start += duration + air;
        }
    }
    result
}

fn stretch_peak(notes: &mut [TunedNote], limit: f64, key: &str, school: ChantSchool) {
    let peak = notes
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            a.length_beats
                .total_cmp(&b.length_beats)
                .then_with(|| height(a).total_cmp(&height(b)))
        })
        .unwrap()
        .0;
    let onset = notes[peak].start_beats;
    let next = notes
        .iter()
        .find(|n| n.start_beats > onset)
        .map_or(limit, |n| n.start_beats);
    let desired = (1.5 * notes[peak].length_beats).min(limit - onset);
    // When the line is legato, borrow up to a third of the remaining phrase
    // and compress its tail, preserving its final release.
    let extended_end = (onset + desired).min(next + (limit - next) / 3.);
    if extended_end > next && next < limit {
        let factor = (limit - extended_end) / (limit - next);
        for n in notes.iter_mut().filter(|n| n.start_beats >= next) {
            n.start_beats = extended_end + (n.start_beats - next) * factor;
            n.length_beats *= factor;
        }
    }
    // A held final syllable may already touch the clip edge. Borrow some
    // time before it, keeping the opening attack and the cadence release.
    let missing = (1.5 * notes[peak].length_beats - (extended_end - onset)).max(0.);
    let advance = missing.min(onset / 3.);
    if advance > 0. {
        let factor = (onset - advance) / onset;
        for n in notes.iter_mut().filter(|n| n.start_beats < onset) {
            n.start_beats *= factor;
            n.length_beats *= factor;
        }
        notes[peak].start_beats -= advance;
    }
    let n = &mut notes[peak];
    n.length_beats = n.length_beats.max(extended_end - onset).min(limit - onset);
    n.length_beats += advance;
    let origin = height(n);
    let count = if school == ChantSchool::KauthumaNoord {
        2
    } else {
        3
    };
    let mut h = origin;
    let mut steps = [0.; 3];
    for drop in &mut steps[..count] {
        h = lower_step(h, key, school);
        *drop = h - origin;
    }
    n.ornament = PitchOrnament::Karsana {
        steps,
        count: count as u8,
    };
}

fn repeat_cell(notes: &mut Vec<TunedNote>, limit: f64) -> Result<(), String> {
    let mut starts: Vec<_> = notes.iter().map(|n| n.start_beats).collect();
    starts.dedup();
    if starts.len() < 2 {
        return Err("Kies een zin met minstens twee verschillende inzetten.".into());
    }
    let has_cadence = starts.len() >= 3;
    let turn = if has_cadence {
        starts[starts.len() - 1]
    } else {
        limit
    };
    let cell_start = starts[(starts.len() - usize::from(has_cadence)).saturating_sub(4)];
    let span = turn - cell_start;
    let factor = 1. / 1.94;
    let mut repeat = Vec::new();
    for n in notes
        .iter_mut()
        .filter(|n| n.start_beats >= cell_start && n.start_beats < turn)
    {
        let offset = n.start_beats - cell_start;
        n.length_beats = n.length_beats.min(turn - n.start_beats) * factor;
        n.start_beats = cell_start + offset * factor;
        repeat.push(TunedNote {
            start_beats: cell_start + span * factor + offset * factor * 0.94,
            length_beats: n.length_beats * 0.94,
            velocity: n.velocity * 0.86,
            ..*n
        });
    }
    notes.extend(repeat);
    Ok(())
}

fn breath_cut(notes: &[TunedNote]) -> f64 {
    // Find the longest active phrase, joining short articulation gaps but never
    // choosing an existing breath. Chords and overlapping sustains share a run.
    let mut run_start = notes[0].start_beats;
    let mut run_end = run_start;
    let mut longest = (run_start, run_end);
    for n in notes {
        if n.start_beats - run_end >= 0.75 {
            if run_end - run_start > longest.1 - longest.0 {
                longest = (run_start, run_end);
            }
            run_start = n.start_beats;
        }
        run_end = run_end.max(n.start_beats + n.length_beats);
    }
    if run_end - run_start > longest.1 - longest.0 {
        longest = (run_start, run_end);
    }
    let middle = (longest.0 + longest.1) * 0.5;
    notes
        .iter()
        .filter(|n| n.start_beats >= longest.0 && n.start_beats < longest.1)
        .map(|n| {
            middle.clamp(
                n.start_beats + 0.05 * n.length_beats,
                n.start_beats + 0.95 * n.length_beats,
            )
        })
        .min_by(|a, b| (middle - a).abs().total_cmp(&(middle - b).abs()))
        .unwrap()
}

fn cut_silence(
    clip: &mut NoteClip,
    notes: &mut Vec<TunedNote>,
    bpm: f64,
    bounded: bool,
) -> Result<(f64, f64), String> {
    let original = pattern(clip);
    let desired_gap = (0.72 * bpm / 60.).clamp(0.75, 1.8);
    let gap = if bounded {
        desired_gap.min((original * 0.48).max(0.75))
    } else {
        desired_gap
    };
    let factor = if bounded {
        (original - gap) / original
    } else {
        1.
    };
    if factor <= 0. {
        return Err("Deze zin is te kort voor een adempauze.".into());
    }
    let cut = breath_cut(notes);
    let mut tails = Vec::new();
    for n in notes.iter_mut() {
        let end = n.start_beats + n.length_beats;
        if n.start_beats >= cut {
            n.start_beats = n.start_beats * factor + gap;
            n.length_beats *= factor;
        } else if end > cut {
            tails.push(TunedNote {
                start_beats: cut * factor + gap,
                length_beats: (end - cut) * factor,
                ..*n
            });
            n.length_beats = (cut - n.start_beats) * factor;
            n.start_beats *= factor;
        } else {
            n.start_beats *= factor;
            n.length_beats *= factor;
        }
    }
    notes.extend(tails);
    if !bounded {
        clip.length_beats += gap;
    }
    Ok((cut * factor, cut * factor + gap))
}

fn bridges<'a>(notes: &[TunedNote], key_at: impl Fn(f64) -> &'a str) -> Vec<TunedNote> {
    let mut bridges = Vec::new();
    let Some(first) = notes.first() else {
        return bridges;
    };
    let mut sounding_end = first.start_beats;
    for note in notes {
        let gap = note.start_beats - sounding_end;
        if gap >= 0.75 - 1e-9 {
            let tonic = f32::from(parse_tonic_pc(key_at(sounding_end))) * 100.;
            let root = tonic + ((height(note) - tonic) / 1200.).round() * 1200.;
            let mut bridge = TunedNote {
                start_beats: sounding_end + gap * 0.08,
                length_beats: gap * 0.84,
                velocity: 0.42,
                ornament: PitchOrnament::Vinata { drop_cents: -35. },
                ..*note
            };
            let target = if bridges.len().is_multiple_of(2) {
                root
            } else {
                root + 498.045
            };
            set_height(&mut bridge, target + 35.);
            bridges.push(bridge);
        }
        sounding_end = sounding_end.max(note.start_beats + note.length_beats);
    }
    bridges
}

pub fn apply_parvan_timing(
    clip: &mut NoteClip,
    tempo_bpm: f64,
    school: ChantSchool,
) -> Result<String, String> {
    let mut notes = read_clip(clip, tempo_bpm)?;
    let median = median_length(&notes);
    let audible_end = pattern(clip).min(clip.length_beats);
    let active_len = notes.partition_point(|n| n.start_beats < audible_end - 1e-6);
    if active_len == 0 {
        return Err("Geen hoorbare noten binnen de cliplengte.".into());
    }
    let start = notes[0].start_beats;
    let span = (audible_end - start).max(1e-3);
    let beats_per_sec = tempo_bpm / 60.;
    let aim = match school {
        ChantSchool::KauthumaNoord => 5.8,
        ChantSchool::KauthumaZuid => 7.,
        ChantSchool::Jaiminiya => 8.1,
    };
    let mut groups = Vec::new();
    let mut i = 0;
    let mut previous: Option<f32> = None;
    while i < active_len {
        let end =
            i + notes[i..active_len].partition_point(|n| n.start_beats == notes[i].start_beats);
        let chord = &notes[i..end];
        let h = chord.iter().map(height).fold(f32::NEG_INFINITY, f32::max);
        let leap = previous.is_some_and(|p| (h - p).abs() >= 400.);
        let pull = chord
            .iter()
            .any(|n| matches!(n.ornament, PitchOrnament::Karsana { .. }));
        let weight = if leap || pull {
            3.
        } else if chord.iter().any(|n| n.length_beats >= median * 1.35) {
            2.
        } else {
            1.
        };
        groups.push((i..end, weight));
        previous = Some(h);
        i = end;
    }
    let gap = (beats_per_sec * 0.58).clamp(0.75, 1.8);
    let count_at = |duration_s: f64| (span + gap) / (duration_s * beats_per_sec + gap);
    // Keep every complete exhalation in the school's 5.5..8.5 s window.
    // A short clip can carry one shorter breath; a long sparse clip leaves
    // real silence between its few available syllables.
    let max_count = (count_at(5.5).floor() as usize).clamp(1, groups.len());
    let min_count = (count_at(8.5).ceil() as usize).clamp(1, max_count);
    let breaths = (count_at(aim).round() as usize).clamp(min_count, max_count);
    let available = (span - gap * (breaths - 1) as f64) / breaths as f64;
    let sung = available.min(8.5 * beats_per_sec);
    for phrase in 0..breaths {
        let from = phrase * groups.len() / breaths;
        let to = (phrase + 1) * groups.len() / breaths;
        let gs = &groups[from..to];
        let unit = sung / gs.iter().map(|(_, w)| *w).sum::<f64>();
        let mut pos = start + phrase as f64 * (available + gap);
        for (index, (range, weight)) in gs.iter().enumerate() {
            let u = index as f64 / (gs.len().saturating_sub(1).max(1) as f64);
            let length = unit * weight;
            for n in &mut notes[range.clone()] {
                n.start_beats = pos;
                n.length_beats = length;
                n.velocity = (0.72 + 0.13 * (std::f64::consts::PI * u).sin() - 0.21 * u)
                    * (0.8 + 0.2 * n.velocity);
            }
            pos += length;
        }
    }
    write_clip(clip, &mut notes, tempo_bpm)?;
    Ok(format!(
        "Tijd die ademt toegepast op {} noten.",
        notes.len()
    ))
}

fn transform(
    clip: &mut NoteClip,
    key: &str,
    bpm: f64,
    school: ChantSchool,
    op: SamavikaraOp,
    bounded: bool,
) -> Result<Option<(f64, f64)>, String> {
    if op == SamavikaraOp::Parvan {
        apply_parvan_timing(clip, bpm, school)?;
        return Ok(None);
    }
    let mut notes = read_clip(clip, bpm)?;
    let limit = pattern(clip);
    let mut silence = None;
    match op {
        SamavikaraOp::Vikara => {
            let first = notes[0].start_beats;
            let last = notes.last().unwrap().start_beats;
            let mut previous = height(&notes[0]);
            for n in &mut notes {
                let source_height = height(n);
                if n.start_beats > first && n.start_beats < last {
                    let step = lower_step(source_height, key, school);
                    let comma = if source_height > previous {
                        21.51
                    } else {
                        -21.51
                    };
                    set_height(n, step + comma);
                }
                previous = source_height;
            }
        }
        SamavikaraOp::Vislesana => notes = split_long(&notes, bpm),
        SamavikaraOp::Vikarsana => stretch_peak(&mut notes, limit, key, school),
        SamavikaraOp::Abhyasa => repeat_cell(&mut notes, limit)?,
        SamavikaraOp::Virama => {
            silence = Some(cut_silence(
                clip,
                &mut notes,
                bpm,
                bounded || clip.loop_beats.is_some(),
            )?)
        }
        SamavikaraOp::Stobha => notes.extend(bridges(&notes, |_| key)),
        SamavikaraOp::Parvan => unreachable!(),
    }
    write_clip(clip, &mut notes, bpm)?;
    Ok(silence)
}

pub fn apply_samavikara_clip(
    clip: &mut NoteClip,
    key: &str,
    tempo_bpm: f64,
    school: ChantSchool,
    op: SamavikaraOp,
) -> Result<String, String> {
    let mut next = clip.clone();
    transform(&mut next, key, tempo_bpm, school, op, false)?;
    *clip = next;
    Ok(format!("{} toegepast op deze zin.", op.label_nl()))
}

const FORMANT: &str = "instrument.formant_shift";
const BRIDGE: &str = "stem_brug";
const BRIDGE_CORNERS: [&str; 4] = [
    "throat_choir",
    "breath_voice",
    "ferrofluid_choir",
    "bansuri_flute",
];

fn choir() -> Track {
    Track {
        gain_db: -15.,
        instrument: Some(Device {
            kind: "chimera".into(),
            corners: BRIDGE_CORNERS.map(str::to_owned).into(),
            params: [("faces".into(), Setting::Number(10.))].into(),
            ..Device::default()
        }),
        ..Track::default()
    }
}

fn note_indices(track: &Track, idx: Option<usize>) -> Result<Vec<usize>, String> {
    let indices: Vec<_> = track
        .clips
        .iter()
        .enumerate()
        .filter(|(i, c)| idx.is_none_or(|j| *i == j) && matches!(c, Clip::Notes(_)))
        .map(|(i, _)| i)
        .collect();
    if indices.is_empty() {
        return Err("Kies een spoor of een stukje met noten.".into());
    }
    Ok(indices)
}

fn add_formants(track: &mut Track, points: &[(f64, f64)], bpm: f64) {
    let frame = |t: f64| (t * f64::from(SAMPLE_RATE) * 60. / bpm).round() as u64;
    let lane = track.automation.entry(FORMANT.into()).or_default();
    for &(beat, value) in points {
        match lane.binary_search_by_key(&frame(beat), |(t, _)| frame(*t)) {
            Ok(i) => lane[i] = (beat, Setting::Number(value)),
            Err(i) => lane.insert(i, (beat, Setting::Number(value))),
        }
    }
}

fn clip_bounds(c: &Clip) -> (f64, f64) {
    match c {
        Clip::Notes(n) => (n.start_beats, n.start_beats + n.length_beats),
        Clip::Audio(a) => (a.start_beats, a.start_beats + a.length_beats),
    }
}

fn reserve_events(budget: &mut usize, cycles: u64, per_cycle: usize) -> Result<(), String> {
    let events = usize::try_from(cycles)
        .ok()
        .and_then(|n| n.checked_mul(per_cycle))
        .and_then(|n| budget.checked_sub(n));
    *budget =
        events.ok_or("Deze herhaling is te lang om uit te schrijven. Kies een korter stukje.")?;
    Ok(())
}

/// Use the union of sounding ranges across chords, recordings and repeated clips.
/// Sample positions for one rendition of a structural edit. The sounding
/// approach [start, approach_end) alone supplies the loudness reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EarAnchor {
    pub start: u64,
    pub approach_end: u64,
    pub end: u64,
}

impl EarAnchor {
    pub(crate) fn from_beats(start: f64, approach_end: f64, end: f64, bpm: f64) -> Self {
        let frame = |beat| crate::engine::frame_at(beat, bpm);
        Self {
            // The final second of a sustained approach identifies the syllable while
            // keeping an hour-long held note from expanding the audition buffer.
            start: frame(start).max(frame(approach_end).saturating_sub(u64::from(SAMPLE_RATE))),
            approach_end: frame(approach_end),
            end: frame(end),
        }
    }
}

fn project_bridges(
    project: &mut Project,
    source: &str,
    indices: &[usize],
) -> Result<Option<EarAnchor>, String> {
    if source == BRIDGE {
        return Err("Kies de melodie die het koor moet beantwoorden.".into());
    }
    let track = &project.tracks[source];
    let start = indices
        .iter()
        .map(|&i| clip_bounds(&track.clips[i]).0)
        .fold(f64::INFINITY, f64::min);
    let end = indices
        .iter()
        .map(|&i| clip_bounds(&track.clips[i]).1)
        .fold(0., f64::max);
    let mut sounding = Vec::new();
    let mut budget = MAX_WRITTEN_EVENTS;
    for clip in &track.clips {
        let Clip::Notes(c) = clip else {
            // A recorded clip occupies its full audible range. Count it in the
            // union so the answer never sings over the recording.
            let (a, b) = clip_bounds(clip);
            let a = a.max(start);
            let b = b.min(end);
            if b > a {
                reserve_events(&mut budget, 1, 1)?;
                sounding.push(TunedNote {
                    start_beats: a,
                    length_beats: b - a,
                    pitch: 60,
                    cents: 0.,
                    velocity: 1.,
                    ornament: PitchOrnament::None,
                });
            }
            continue;
        };
        let clip_end = c.start_beats + c.length_beats;
        if clip_end <= start || c.start_beats >= end {
            continue;
        }
        let notes = parse_tuned_notes(&c.notes)?;
        if notes.is_empty() {
            continue;
        }
        let period = pattern(c);
        let first = ((start - c.start_beats) / period).floor().max(0.) as u64;
        let repeat_count = ((end.min(clip_end) - c.start_beats) / period).ceil() as u64;
        reserve_events(&mut budget, repeat_count.saturating_sub(first), notes.len())?;
        for cycle in first..repeat_count {
            for n in &notes {
                let onset = c.start_beats + cycle as f64 * period + n.start_beats;
                let release = (onset + n.length_beats).min(end).min(clip_end);
                let onset = onset.max(start);
                if release > onset {
                    sounding.push(TunedNote {
                        start_beats: onset,
                        length_beats: release - onset,
                        ..*n
                    });
                }
            }
        }
    }
    sounding.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let mut new_notes = bridges(&sounding, |beat| project.key_at(beat));
    for note in &mut new_notes {
        if !crate::nada_yoga::permits_pitch(project, note.start_beats, note.pitch) {
            let closest = (0..=127)
                .filter(|pitch| crate::nada_yoga::permits_pitch(project, note.start_beats, *pitch))
                .min_by_key(|pitch| (pitch.abs_diff(note.pitch), std::cmp::Reverse(*pitch)))
                .expect("every scale contains a tonic");
            // Start the sung approach 35 cents above its new landing degree.
            set_height(note, f32::from(closest) * 100. + 35.);
        }
        if let Some(end) = project
            .sections
            .values()
            .flat_map(|s| [s.start_beats, s.start_beats + s.length_beats])
            .filter(|&b| b > note.start_beats)
            .min_by(f64::total_cmp)
        {
            note.length_beats = note.length_beats.min(end - note.start_beats);
        }
    }
    let anchor = new_notes.first().and_then(|bridge| {
        let prior = sounding
            .iter()
            .filter(|n| n.start_beats < bridge.start_beats)
            .max_by(|a, b| {
                (a.start_beats + a.length_beats).total_cmp(&(b.start_beats + b.length_beats))
            })?;
        let resume = sounding
            .iter()
            .find(|n| n.start_beats >= bridge.start_beats + bridge.length_beats)?;
        Some(EarAnchor::from_beats(
            prior.start_beats,
            prior.start_beats + prior.length_beats,
            resume.start_beats + resume.length_beats.min(project.tempo_bpm / 60.),
            project.tempo_bpm,
        ))
    });
    if let Some(t) = project.tracks.get(BRIDGE) {
        if !t
            .instrument
            .as_ref()
            .is_some_and(|d| d.kind == "chimera" && d.corners == BRIDGE_CORNERS)
        {
            return Err("De naam stem_brug is al in gebruik door een ander spoor.".into());
        }
    } else if new_notes.is_empty() {
        return Err("Deze melodie heeft nog geen ademruimte van driekwart tel.".into());
    } else {
        project.tracks.insert(BRIDGE.into(), choir());
        project.order.push(BRIDGE.into());
    }
    let track = project.tracks.get_mut(BRIDGE).unwrap();
    // Replace only previously generated single-note vowel bridge clips in this range,
    // preserving any hand-edited audio or multi-note MIDI clips on stem_brug.
    let is_generated_bridge = |c: &Clip| -> bool {
        let Clip::Notes(nc) = c else {
            return false;
        };
        let mut lines = nc.notes.lines().filter(|l| !l.trim().is_empty());
        matches!(
            (lines.next(), lines.next()),
            (Some(line), None) if line.contains("~vinata:")
        )
    };
    track.clips.retain(|c| {
        let (a, b) = clip_bounds(c);
        b <= start || a >= end || !is_generated_bridge(c)
    });
    if let Some(lane) = track.automation.get_mut(FORMANT) {
        lane.retain(|(t, _)| *t < start || *t > end);
        if lane.is_empty() {
            track.automation.remove(FORMANT);
        }
    }
    for n in new_notes {
        let onset = n.start_beats;
        let len = n.length_beats;
        track.clips.push(Clip::Notes(NoteClip {
            start_beats: onset,
            length_beats: len,
            notes: TunedNote {
                start_beats: 0.,
                ..n
            }
            .to_line(),
            loop_beats: None,
        }));
        add_formants(
            track,
            &[
                (onset, -3.),
                (onset + len * 0.32, 0.5),
                (onset + len * 0.68, 3.),
                (onset + len, -4.),
            ],
            project.tempo_bpm,
        );
    }
    track
        .clips
        .sort_by(|a, b| clip_bounds(a).0.total_cmp(&clip_bounds(b).0));
    Ok(anchor)
}

pub fn apply_samavikara_project(
    project: &mut Project,
    track_name: &str,
    clip_idx: Option<usize>,
    op: SamavikaraOp,
) -> Result<String, String> {
    apply_samavikara_anchored(project, track_name, clip_idx, op).map(|(summary, _)| summary)
}

pub fn apply_samavikara_anchored(
    project: &mut Project,
    track_name: &str,
    clip_idx: Option<usize>,
    op: SamavikaraOp,
) -> Result<(String, Option<[EarAnchor; 2]>), String> {
    let mut anchors = None;
    project.validate()?;
    let mut next = project.clone();
    let mut budget = MAX_WRITTEN_EVENTS;
    let track = next
        .tracks
        .get(track_name)
        .ok_or_else(|| format!("Spoor {track_name} ontbreekt."))?;
    let indices = note_indices(track, clip_idx)?;
    let school = ChantSchool::from_project(&next);
    let bpm = next.tempo_bpm;
    if op == SamavikaraOp::Stobha {
        anchors = project_bridges(&mut next, track_name, &indices)?.map(|a| [a, a]);
    } else {
        for &idx in &indices {
            let track = &next.tracks[track_name];
            let (start, end) = clip_bounds(&track.clips[idx]);
            let gap = (0.72 * bpm / 60.).clamp(0.75, 1.8);
            let section_boundary = next
                .sections
                .values()
                .flat_map(|s| [s.start_beats, s.start_beats + s.length_beats])
                .any(|b| b >= end && b < end + gap);
            let bounded = section_boundary
                || track.clips.iter().enumerate().any(|(i, c)| {
                    i != idx && {
                        let (a, b) = clip_bounds(c);
                        a < end + gap && b > start
                    }
                });
            let key = next.key_at(start).to_owned();
            let track = next.tracks.get_mut(track_name).unwrap();
            let Clip::Notes(clip) = &mut track.clips[idx] else {
                unreachable!()
            };
            let original = if op == SamavikaraOp::Virama && anchors.is_none() {
                let notes = read_clip(clip, bpm)?;
                let cut = breath_cut(&notes);
                notes
                    .into_iter()
                    .rev()
                    .find(|n| n.start_beats < cut && n.start_beats + n.length_beats > cut)
                    .map(|n| (cut, n))
            } else {
                None
            };
            let silence = transform(clip, &key, bpm, school, op, bounded)?;
            if let (Some((cut, n)), Some((a, b))) = (original, silence) {
                let factor = a / cut;
                let shared = n.start_beats;
                let resume = (n.start_beats + n.length_beats - cut).min(bpm / 60.);
                anchors = Some([
                    EarAnchor::from_beats(start + shared, start + cut, start + cut + resume, bpm),
                    EarAnchor::from_beats(
                        start + shared * factor,
                        start + a,
                        start + b + resume * factor,
                        bpm,
                    ),
                ]);
            }
            let period = pattern(clip);
            let length = clip.length_beats;
            let chimera = track
                .instrument
                .as_ref()
                .is_some_and(|d| d.kind == "chimera");
            if silence.is_none() && !(op == SamavikaraOp::Vikara && chimera) {
                continue;
            }
            let cycles = (length / period).ceil() as u64;
            reserve_events(&mut budget, cycles, 4)?;
            for cycle in 0..cycles {
                let offset = start + cycle as f64 * period;
                let tail = (offset + period).min(start + length);
                if let Some((a, b)) = silence {
                    let a = offset + a;
                    let b = (offset + b).min(tail);
                    if b <= a {
                        continue;
                    }
                    let prior = crate::project::tide_value(&next.tide, offset);
                    let base = crate::project::tide_value(&next.tide, b);
                    let frame = |beat: f64| crate::engine::frame_at(beat, bpm);
                    next.tide
                        .retain(|p| frame(p.beat) < frame(a) || frame(p.beat) > frame(b));
                    for (t, v, snap) in [(offset, prior, false), (a, 0.06, true), (b, base, true)] {
                        match next.tide.binary_search_by_key(&frame(t), |p| frame(p.beat)) {
                            Ok(i) => {
                                next.tide[i] = TidePoint {
                                    beat: t,
                                    value: v,
                                    snap,
                                }
                            }
                            Err(i) => next.tide.insert(
                                i,
                                TidePoint {
                                    beat: t,
                                    value: v,
                                    snap,
                                },
                            ),
                        }
                    }
                } else {
                    let span = tail - offset;
                    add_formants(
                        track,
                        &[
                            (offset, 0.),
                            (offset + 0.45 * span, -1.2),
                            (offset + 0.68 * span, 0.65),
                            (tail, 0.),
                        ],
                        bpm,
                    );
                }
            }
        }
    }
    next.validate()?;
    *project = next;
    Ok((
        format!("{} toegepast op {track_name}.", op.label_nl()),
        anchors,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use std::path::Path;

    fn phrase() -> NoteClip {
        NoteClip {
            length_beats: 4.,
            notes: "0 G4 0.3 0.8\n0.4 F4 1.15 0.74\n1.6 D4+3.9c 0.3 0.8\n3 C4 0.7 0.66".into(),
            ..Default::default()
        }
    }

    fn project(kind: &str) -> Project {
        Project {
            tempo_bpm: 240.,
            key: "C minor".into(),
            order: vec!["stem".into()],
            tracks: [(
                "stem".into(),
                Track {
                    instrument: Some(Device {
                        kind: kind.into(),
                        ..Device::default()
                    }),
                    clips: vec![Clip::Notes(phrase())],
                    ..Track::default()
                },
            )]
            .into(),
            ..Project::default()
        }
    }

    fn selected(p: &Project) -> &NoteClip {
        let Clip::Notes(c) = &p.tracks["stem"].clips[0] else {
            unreachable!()
        };
        c
    }

    #[test]
    fn each_phrase_operation_validates_and_renders_on_both_voices() {
        for kind in ["bansuri", "chimera"] {
            for op in SamavikaraOp::ALL {
                let mut p = project(kind);
                let before = p.clone();
                let summary = apply_samavikara_project(&mut p, "stem", Some(0), op).unwrap();
                assert!(!summary.contains('\u{2014}'));
                assert_ne!(before, p, "{kind} {op:?}");
                p.validate().unwrap();
                let mut audio = vec![[0.; 2]; 60000];
                Engine::prepare(&p, Path::new("."), None)
                    .unwrap()
                    .render(&mut audio);
                assert!(
                    audio
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() <= 1.),
                    "{kind} {op:?}"
                );
                assert!(
                    audio.iter().flatten().any(|v| v.abs() > 0.005),
                    "{kind} {op:?}"
                );
                let notes = parse_tuned_notes(&selected(&p).notes).unwrap();
                match op {
                    SamavikaraOp::Vikara => {
                        assert_eq!(notes[0].pitch, 67);
                        assert_eq!(notes.last().unwrap().pitch, 60);
                        assert!((notes[1].cents + 35.20).abs() < 0.1);
                        assert_eq!(
                            p.tracks["stem"].automation.contains_key(FORMANT),
                            kind == "chimera"
                        );
                    }
                    SamavikaraOp::Vislesana => {
                        assert_eq!(notes.len(), 7);
                        for pair in notes[1..4].windows(2) {
                            assert!(
                                (pair[1].start_beats
                                    - (pair[0].start_beats + pair[0].length_beats)
                                    - 0.18)
                                    .abs()
                                    < 1e-8
                            );
                        }
                    }
                    SamavikaraOp::Vikarsana => {
                        assert!(notes[1].length_beats > 1.15);
                        assert!(matches!(
                            notes[1].ornament,
                            PitchOrnament::Karsana { count: 3, .. }
                        ));
                    }
                    SamavikaraOp::Abhyasa => {
                        assert_eq!(notes.len(), 7);
                        assert_eq!(notes.last().unwrap().start_beats, 3.);
                        assert!((notes[3].velocity / notes[0].velocity - 0.86).abs() < 1e-9);
                    }
                    SamavikaraOp::Virama => {
                        let cut = p
                            .tide
                            .iter()
                            .find(|pt| pt.snap && pt.value == 0.06)
                            .unwrap()
                            .beat;
                        let after = notes
                            .iter()
                            .filter(|n| n.start_beats >= cut)
                            .map(|n| n.start_beats)
                            .fold(f64::INFINITY, f64::min);
                        assert!(after - cut >= 0.75);
                        assert!(notes.iter().all(|n| n.start_beats >= after
                            || n.start_beats + n.length_beats <= cut + 1e-9));
                    }
                    SamavikaraOp::Stobha => {
                        assert_eq!(selected(&p), selected(&before));
                        let t = &p.tracks[BRIDGE];
                        assert_eq!(t.clips.len(), 1);
                        assert_eq!(t.automation[FORMANT].len(), 4);
                        assert_eq!(
                            t.instrument.as_ref().unwrap().params["faces"],
                            Setting::Number(10.)
                        );
                        let previous = p.clone();
                        apply_samavikara_project(&mut p, "stem", Some(0), op).unwrap();
                        assert_eq!(p, previous);
                    }
                    SamavikaraOp::Parvan => {}
                }
            }
        }
    }

    #[test]
    fn passing_pitch_uses_the_comma_of_its_approach() {
        let mut line = NoteClip {
            length_beats: 5.,
            notes: "0 C4 1 1\n1 F4 1 1\n2 G4 1 1\n3 F4 1 1\n4 C4 1 1".into(),
            ..Default::default()
        };
        apply_samavikara_clip(
            &mut line,
            "C",
            96.,
            ChantSchool::KauthumaZuid,
            SamavikaraOp::Vikara,
        )
        .unwrap();
        let n = parse_tuned_notes(&line.notes).unwrap();
        assert!((height(&n[1]) - height(&n[3]) - 43.02).abs() < 0.001);
    }

    #[test]
    fn atomic_selection_failure_preserves_every_clip() {
        let mut p = project("bansuri");
        p.tracks
            .get_mut("stem")
            .unwrap()
            .clips
            .push(Clip::Notes(NoteClip {
                start_beats: 4.,
                length_beats: 1.,
                notes: "0 C4 1 1".into(),
                loop_beats: None,
            }));
        let original = p.clone();
        assert!(apply_samavikara_project(&mut p, "stem", None, SamavikaraOp::Abhyasa).is_err());
        assert_eq!(p, original);
        assert!(apply_samavikara_project(&mut p, "stem", Some(5), SamavikaraOp::Virama).is_err());
        assert_eq!(p, original);
        apply_samavikara_project(&mut p, "stem", Some(0), SamavikaraOp::Virama).unwrap();
        assert_eq!(selected(&p).length_beats, 4.);
    }

    #[test]
    fn loop_expansion_and_invalid_clip_boundaries_fail_before_publication() {
        let mut p = project("chimera");
        let Clip::Notes(c) = &mut p.tracks.get_mut("stem").unwrap().clips[0] else {
            unreachable!()
        };
        c.loop_beats = Some(4.);
        c.length_beats = 80_000_000.;
        let old = p.clone();
        for op in [
            SamavikaraOp::Vikara,
            SamavikaraOp::Virama,
            SamavikaraOp::Stobha,
        ] {
            assert!(apply_samavikara_project(&mut p, "stem", None, op).is_err());
            assert_eq!(p, old);
        }
        let mut broken = NoteClip {
            length_beats: 0.1,
            ..phrase()
        };
        let old = broken.clone();
        for op in SamavikaraOp::ALL {
            assert!(
                apply_samavikara_clip(&mut broken, "C", 96., ChantSchool::default(), op).is_err()
            );
            assert_eq!(broken, old);
        }
    }

    #[test]
    fn middle_cut_bisects_a_sounding_phrase_and_choir_lands_at_exact_tonic() {
        let mut p = project("bansuri");
        apply_samavikara_project(&mut p, "stem", None, SamavikaraOp::Virama).unwrap();
        let drop = p
            .tide
            .iter()
            .find(|pt| pt.snap && pt.value == 0.06)
            .unwrap();
        assert!((drop.beat - 0.95).abs() < 1e-8);
        apply_samavikara_project(&mut p, "stem", None, SamavikaraOp::Stobha).unwrap();
        for (i, c) in p.tracks[BRIDGE].clips.iter().enumerate() {
            let Clip::Notes(c) = c else { unreachable!() };
            let n = parse_tuned_notes(&c.notes).unwrap()[0];
            let landing = height(&n) + n.ornament.eval_cents(1., 1., ChantSchool::default()).0;
            let expected = if i.is_multiple_of(2) { 0. } else { 498.045 };
            assert!((landing.rem_euclid(1200.) - expected).abs() < 0.001);
        }
    }

    #[test]
    fn folding_keeps_each_microtonal_descent_and_both_endpoints() {
        let original =
            parse_tuned_notes("0 G4 1 1\n1 F4-2c 1 1\n2 E4-14c 1 1\n3 D4+4c 1 1\n4 C4 1 1")
                .unwrap();
        let y = extract_yoni(&original);
        let target = parse_tuned_notes("0 A4 2 0.8\n2 A4 1 0.8").unwrap();
        let out = uha_adapt(&y, &target, "C", ChantSchool::KauthumaZuid);
        assert_eq!(out.len(), 2);
        assert_eq!(height(&out[0]), height(&original[0]));
        assert_eq!(height(&out[1]), height(&original[4]));
        assert_eq!(
            out[0].ornament,
            PitchOrnament::Karsana {
                steps: [-202., -314., -496.],
                count: 3
            }
        );
        let mut reversed = target.clone();
        reversed.reverse();
        assert_eq!(
            uha_adapt(&y, &reversed, "C", ChantSchool::KauthumaZuid),
            out
        );
        let one = uha_adapt(&y, &target[..1], "C", ChantSchool::KauthumaZuid);
        assert_eq!(one.last().unwrap().pitch, 60);
        assert_eq!(
            one.last().unwrap().start_beats + one.last().unwrap().length_beats,
            2.
        );
    }

    #[test]
    fn expansion_pins_apex_to_longest_syllable_then_descends() {
        let notes = parse_tuned_notes("0 D4 1 1\n1 G4+2c 1 1\n2 C4 1 1").unwrap();
        let rhythm =
            parse_tuned_notes("0 A3 1 1\n1 A3 0.5 1\n2 A3 2 1\n4 A3 1 1\n5 A3 1 1\n6 A3 1 1")
                .unwrap();
        let out = uha_adapt(
            &extract_yoni(&notes),
            &rhythm,
            "C",
            ChantSchool::KauthumaZuid,
        );
        assert_eq!(
            (out[0].pitch, out[2].pitch, out[2].cents, out[5].pitch),
            (62, 67, 2., 60)
        );
        assert!(height(&out[2]) > height(&out[3]) && height(&out[3]) > height(&out[4]));
        for (n, r) in out.iter().zip(rhythm) {
            assert_eq!(
                (n.start_beats, n.length_beats),
                (r.start_beats, r.length_beats)
            );
        }
    }

    #[test]
    fn parvan_gives_leaps_and_pulls_three_units_and_has_no_bar_accent() {
        let mut c = NoteClip {
            start_beats: 0.,
            length_beats: 6.,
            loop_beats: None,
            notes: "0 D4 0.6 0.8\n1 E4 1.4 0.8\n2 A4 0.6 0.8\n3 G4 0.6 0.8 ~karsana:-182".into(),
        };
        let mut displaced = c.clone();
        displaced.start_beats = 1.37;
        for clip in [&mut c, &mut displaced] {
            apply_parvan_timing(clip, 60., ChantSchool::KauthumaZuid).unwrap();
        }
        assert_eq!(c.notes, displaced.notes);
        let n = parse_tuned_notes(&c.notes).unwrap();
        for (note, ratio) in n.iter().zip([1., 2., 3., 3.]) {
            assert!((note.length_beats / n[0].length_beats - ratio).abs() < 1e-8);
        }
        assert!(n[0].velocity > n[3].velocity);
        let mut long = phrase();
        long.length_beats = 21.;
        apply_parvan_timing(&mut long, 60., ChantSchool::KauthumaZuid).unwrap();
        let long = parse_tuned_notes(&long.notes).unwrap();
        let gaps: Vec<_> = long
            .windows(2)
            .map(|pair| pair[1].start_beats - pair[0].start_beats - pair[0].length_beats)
            .filter(|&g| g >= 0.74999)
            .collect();
        assert_eq!(gaps.len(), 2);
    }
}
