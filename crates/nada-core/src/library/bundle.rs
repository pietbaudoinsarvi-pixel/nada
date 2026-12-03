use super::*;
use crate::{
    Assets, Engine, PROJECT_FILE, SAMPLE_RATE, Session,
    audio::decode_wav,
    devices::{
        chimera::Archetype,
        neural_amp::{RigEntry, builtin_rig_keys, builtin_rig_names, find_rig, load_rig},
    },
    engine::{audio_cut, frame_at},
    measure::TruePeakMeter,
    project::{
        AudioClip, Automation, Clip, Device, NoteClip, Setting, TidePoint, parse_tuned_notes,
        resolve_target, tide_value,
    },
    rigs::crafted_tone_pads,
};
use std::collections::BTreeSet;

const PREVIEW_FRAMES: usize = 4 * SAMPLE_RATE as usize;
const PEAK_BINS: usize = 256;
const WAV_SPEC: hound::WavSpec = hound::WavSpec {
    channels: 2,
    sample_rate: SAMPLE_RATE,
    bits_per_sample: 32,
    sample_format: hound::SampleFormat::Float,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn write_creation(
    dir: &Path,
    entry: &mut LibraryEntry,
    source: &Project,
    tracks: &[String],
    bars: Option<(f64, f64)>,
    craft: Option<&SoundCraftSpec>,
    assets: AssetSource<'_>,
    preview: Option<&[Frame]>,
) -> Result<()> {
    let tracks = if tracks.is_empty() {
        &source.order
    } else {
        tracks
    };
    let mut project = track_closure(source, tracks)?;
    if let Some((start, end)) = bars {
        if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start {
            return Err(LibraryError::InvalidInput(
                "Expected a finite beat range 0 <= start < end".into(),
            ));
        }
        // Exclude non-overlapping audio before collecting the media closure.
        for track in project.tracks.values_mut() {
            track.clips.retain(|clip| {
                let (at, length) = clip_span(clip);
                at < end && at + length > start
            });
        }
    }

    entry.primary_track = tracks.first().cloned();
    entry.craft = craft.cloned();
    let wavs = sound_references(&project, &source.sounds, entry.craft.as_ref(), true);
    let mut sound_leaves = BTreeSet::new();
    for (name, field) in wavs {
        let mut sound = source
            .sounds
            .get(&name)
            .cloned()
            .ok_or_else(|| missing(&field, &name))?;
        let leaf = fresh_leaf(&mut sound_leaves, &name, ".wav");
        let relative = format!("sounds/{leaf}");
        let dest = dir.join(&relative);
        ensure_dir(&dir.join("sounds"))?;
        if let Some(frames) = assets.memory_frames.get(&name) {
            write_wav(&dest, frames)?;
        } else {
            if !safe_relative(&sound.file) {
                return Err(LibraryError::UnsafePath(PathBuf::from(&sound.file)));
            }
            let source = assets
                .project_dir
                .ok_or_else(|| missing(&field, &name))?
                .join(&sound.file);
            copy_fresh(&source, &dest).map_err(|error| asset_error(error, &field, &name))?;
        }
        if sound.is_microphone_source() {
            sound.mark_microphone_recording();
        }
        sound.file = relative;
        project.sounds.insert(name, sound);
    }

    let rigs = rig_references(&project, entry.craft.as_ref());
    let mut rig_leaves = BTreeSet::new();
    let mut rig_map = BTreeMap::new();
    let mut copied_sources = BTreeMap::new();
    for (name, field) in rigs {
        let requested = Path::new(&name);
        if requested
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(LibraryError::UnsafePath(requested.into()));
        }
        let rig = find_rig(&name, assets.project_dir).map_err(|_| missing(&field, &name))?;
        if let RigEntry::File(source) = rig {
            if !source
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("nam"))
            {
                return Err(LibraryError::InvalidInput(format!(
                    "{field}: expected a .nam file"
                )));
            }
            check_path(&source, false).map_err(|error| asset_error(error, &field, &name))?;
            let relative = match copied_sources.get(&source) {
                Some(relative) => relative,
                None => {
                    let stem = source.file_stem().and_then(OsStr::to_str).unwrap_or("rig");
                    let leaf = fresh_leaf(&mut rig_leaves, stem, ".nam");
                    let relative = format!("rigs/{leaf}");
                    ensure_dir(&dir.join("rigs"))?;
                    copy_fresh(&source, &dir.join(&relative))?;
                    copied_sources.entry(source).or_insert(relative)
                }
            };
            rig_map.insert(name, relative.clone());
        }
    }
    rewrite_rigs(&mut project, entry.craft.as_mut(), &rig_map);
    for rig in rig_references(&Project::default(), entry.craft.as_ref()).into_keys() {
        let path = dir.join(rig);
        load_rig(&RigEntry::File(path)).map_err(LibraryError::InvalidProject)?;
    }

    if let Some(range) = bars {
        project.validate().map_err(LibraryError::InvalidProject)?;
        let staged_assets = Assets::load(&project, dir).map_err(LibraryError::InvalidProject)?;
        cut_project(
            dir,
            &mut project,
            &staged_assets,
            entry.craft.as_ref(),
            range,
            &mut sound_leaves,
        )?;
    }

    entry.key = (!project.key.is_empty()).then(|| project.key.clone());
    entry.tempo_bpm = Some(project.tempo_bpm);
    entry.engine = entry
        .primary_track
        .as_ref()
        .and_then(|name| project.tracks.get(name))
        .and_then(|track| track.instrument.as_ref())
        .map(|device| device.kind.clone());
    let session = write_project(dir, &project)?;
    let arrangement_beats = project
        .tracks
        .values()
        .flat_map(|track| &track.clips)
        .map(|clip| {
            let (start, length) = clip_span(clip);
            start + length
        })
        .fold(0.0, f64::max);
    entry.duration_s =
        bars.map_or(arrangement_beats, |(start, end)| end - start) * 60.0 / project.tempo_bpm;
    let frames;
    let preview = match preview {
        Some(frames) => frames,
        None => {
            frames = render_preview(&session, bars.is_none(), entry.duration_s)?;
            &frames
        }
    };
    if bars.is_none() && arrangement_beats == 0.0 {
        entry.duration_s = preview.len().min(PREVIEW_FRAMES) as f64 / f64::from(SAMPLE_RATE);
    }
    write_preview(dir, entry, preview)
}

pub(super) fn write_sample(
    dir: &Path,
    entry: &mut LibraryEntry,
    input: SampleInput<'_>,
    sound: &Sound,
) -> Result<()> {
    let mut sound = sound.clone();
    let mut name = slug(&entry.name);
    if Archetype::from_key(&name).is_some() {
        name.push_str("-sample");
    }
    let leaf = numbered_leaf("n-", &name, 1, ".wav");
    if sound.is_microphone_source() {
        sound.mark_microphone_recording();
    }
    sound.file = format!("sounds/{leaf}");
    ensure_dir(&dir.join("sounds"))?;
    let dest = dir.join(&sound.file);
    match input {
        SampleInput::File(source) => copy_fresh(source, &dest)
            .map_err(|error| asset_error(error, "sample", &source.to_string_lossy()))?,
        SampleInput::Frames(frames) => write_wav(&dest, frames)?,
    }
    entry.key = sound.key.clone();
    entry.tempo_bpm = sound.source_tempo_bpm;
    entry.sample_sound = Some(name.clone());
    let project = Project {
        sounds: BTreeMap::from([(name.clone(), sound)]),
        ..Project::default()
    };
    let session = write_project(dir, &project)?;
    let audio = session
        .assets()
        .sound_frames(&name)
        .expect("validated sample");
    entry.duration_s = audio.len() as f64 / f64::from(SAMPLE_RATE);
    write_preview(dir, entry, &audio)
}

fn write_project(dir: &Path, project: &Project) -> Result<Session> {
    let text = project.to_text().map_err(LibraryError::InvalidProject)?;
    let session = Session::from_text(dir, &text).map_err(LibraryError::InvalidProject)?;
    write_fresh(&dir.join(PROJECT_FILE), text.as_bytes())?;
    for media in ["sounds", "rigs"] {
        let path = dir.join(media);
        if exists(&path)? {
            sync_dir(&path)?;
        }
    }
    Ok(session)
}

fn render_preview(session: &Session, audition_empty: bool, duration_s: f64) -> Result<Vec<Frame>> {
    let mut playable = session.project.clone();
    if audition_empty {
        let tonic = crafted_tone_pads(&playable.key)[0];
        for track in playable
            .tracks
            .values_mut()
            .filter(|track| track.clips.is_empty())
        {
            if let Some(instrument) = &track.instrument {
                let pitch = if instrument.kind == "drums" {
                    let Some(pad) = instrument
                        .pads
                        .keys()
                        .find_map(|key| key.parse::<u8>().ok())
                    else {
                        continue;
                    };
                    pad
                } else {
                    tonic
                };
                track.clips.push(Clip::Notes(NoteClip {
                    length_beats: 2.0,
                    notes: format!("0 {pitch} 1.5 0.8"),
                    ..NoteClip::default()
                }));
            }
        }
    }
    let mut engine = Engine::with_assets(&playable, session.assets(), None)
        .map_err(LibraryError::InvalidProject)?;
    let arrangement = engine
        .duration()
        .max((duration_s * f64::from(SAMPLE_RATE)).round() as u64);
    let length = arrangement.clamp(1, PREVIEW_FRAMES as u64) as usize;
    let mut frames = vec![[0.0; 2]; length];
    engine.render(&mut frames);
    Ok(frames)
}

fn write_preview(dir: &Path, entry: &mut LibraryEntry, input: &[Frame]) -> Result<()> {
    validate_frames(input)?;
    let input = &input[..input.len().min(PREVIEW_FRAMES)];
    let mut frames = input.to_vec();
    let end = frames.len() - 1;
    let mut meter = TruePeakMeter::new();
    for (i, frame) in frames.iter_mut().enumerate() {
        let fade_in = (i as f32 / (0.005 * SAMPLE_RATE as f32)).min(1.0);
        let fade_out = ((end - i) as f32 / (0.030 * SAMPLE_RATE as f32)).min(1.0);
        *frame = frame.map(|sample| sample * fade_in * fade_out);
        meter.add_frame(frame.map(f64::from));
    }
    let peak = meter.finish();
    let ceiling = 10.0_f64.powf(-1.0 / 20.0);
    if peak > ceiling {
        let scale = ceiling / peak;
        for frame in &mut frames {
            *frame = frame.map(|sample| (f64::from(sample) * scale) as f32);
        }
    }
    entry.peaks = (0..PEAK_BINS)
        .map(|bin| {
            let start = bin * frames.len() / PEAK_BINS;
            let end = ((bin + 1) * frames.len() / PEAK_BINS).max(start + 1);
            let amplitude = frames[start..end]
                .iter()
                .map(|[l, r]| (l.abs() + r.abs()) * 0.5)
                .fold(0.0_f32, f32::max);
            (amplitude * 255.0).round() as u8
        })
        .collect();
    write_wav(&dir.join(PREVIEW), &frames)
}

fn validate_frames(frames: &[Frame]) -> Result<()> {
    if frames.is_empty() || frames.iter().flatten().any(|sample| !sample.is_finite()) {
        return Err(LibraryError::InvalidInput(
            "Audio must contain at least one frame and only finite samples".into(),
        ));
    }
    Ok(())
}

pub(super) fn write_wav(path: &Path, frames: &[Frame]) -> Result<()> {
    validate_frames(frames)?;
    write_audio(path, frames.iter().copied())
}

fn write_audio(path: &Path, frames: impl Iterator<Item = Frame>) -> Result<()> {
    let file = at(path, fs::File::create_new(path))?;
    let mut writer = hound::WavWriter::new(io::BufWriter::new(&file), WAV_SPEC)
        .map_err(|e| wav_error(path, e))?;
    for sample in frames.flatten() {
        writer
            .write_sample(sample)
            .map_err(|e| wav_error(path, e))?;
    }
    writer.finalize().map_err(|e| wav_error(path, e))?;
    at(path, file.sync_all())
}

fn wav_error(path: &Path, error: hound::Error) -> LibraryError {
    LibraryError::InvalidBundle(format!("{}: {error}", path.display()))
}

fn check_wav_header(path: &Path, preview: bool) -> Result<()> {
    check_path(path, false)?;
    let reader = hound::WavReader::open(path).map_err(|e| wav_error(path, e))?;
    let spec = reader.spec();
    let duration = reader.duration();
    let format_ok = match spec.sample_format {
        hound::SampleFormat::Float => spec.bits_per_sample == 32,
        hound::SampleFormat::Int => matches!(spec.bits_per_sample, 8 | 16 | 24 | 32),
    };
    let min_bytes =
        44 + u64::from(duration) * u64::from(spec.channels) * u64::from(spec.bits_per_sample / 8);
    if duration == 0
        || !format_ok
        || !(1..=2).contains(&spec.channels)
        || !(1_000..=768_000).contains(&spec.sample_rate)
        || (preview && (spec != WAV_SPEC || duration > PREVIEW_FRAMES as u32))
        || at(path, fs::metadata(path))?.len() < min_bytes
    {
        return Err(LibraryError::InvalidBundle(format!(
            "{}: invalid WAV header or length",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn read_preview(dir: &Path) -> Result<Arc<[Frame]>> {
    let path = dir.join(PREVIEW);
    check_wav_header(&path, true)?;
    decode_wav(&path, PREVIEW)
        .map(Arc::from)
        .map_err(LibraryError::InvalidBundle)
}

pub(super) fn read(
    dir: &Path,
    id: &LibraryId,
    recent: bool,
    strict: bool,
) -> Result<(LibraryEntry, Project)> {
    let backup = dir.join(RECENT_ENTRY);
    let meta = if recent && exists(&backup)? {
        backup
    } else {
        dir.join(ENTRY)
    };
    check_path(&meta, false)?;
    let entry: LibraryEntry = toml::from_str(&at(&meta, fs::read_to_string(&meta))?)
        .map_err(|e| LibraryError::InvalidBundle(e.to_string()))?;
    if entry.schema_version != SCHEMA_VERSION
        || &entry.id != id
        || entry.name.trim().is_empty()
        || !entry.duration_s.is_finite()
        || entry.duration_s < 0.0
        || entry
            .tempo_bpm
            .is_some_and(|bpm| !bpm.is_finite() || bpm <= 0.0)
        || !(entry.peaks.is_empty() || entry.peaks.len() == PEAK_BINS)
        || (recent && entry.kind != LibraryKind::Creation)
    {
        return Err(LibraryError::InvalidBundle(
            "Invalid Library entry metadata".into(),
        ));
    }
    let document = dir.join(PROJECT_FILE);
    check_path(&document, false)?;
    let text = at(&document, fs::read_to_string(&document))?;
    let project = Project::parse(&text).map_err(LibraryError::InvalidBundle)?;
    if entry
        .primary_track
        .as_ref()
        .is_some_and(|track| !project.tracks.contains_key(track))
        || (entry.kind == LibraryKind::Sample
            && entry
                .sample_sound
                .as_ref()
                .is_none_or(|name| !project.sounds.contains_key(name)))
    {
        return Err(LibraryError::InvalidBundle(
            "Library metadata refers to missing project material".into(),
        ));
    }
    for (name, field) in sound_references(&project, &project.sounds, entry.craft.as_ref(), true) {
        if !project.sounds.contains_key(&name) {
            return Err(missing(&field, &name));
        }
    }
    for sound in project.sounds.values() {
        let path = asset_in_bundle(dir, &sound.file, "sounds", "wav")?;
        if !strict {
            check_wav_header(&path, false)?;
        }
    }
    for (rig, _) in rig_references(&project, entry.craft.as_ref()) {
        let path = asset_in_bundle(dir, &rig, "rigs", "nam")?;
        if strict {
            load_rig(&RigEntry::File(path)).map_err(LibraryError::InvalidBundle)?;
        }
    }
    check_wav_header(&dir.join(PREVIEW), true)?;
    if strict {
        // Session checks decoded WAVs, clip offsets and the actual project routing.
        Session::from_text(dir, &text).map_err(LibraryError::InvalidBundle)?;
    }
    Ok((entry, project))
}

pub(super) fn asset_in_bundle(
    dir: &Path,
    value: &str,
    media: &str,
    extension: &str,
) -> Result<PathBuf> {
    let path = Path::new(value);
    if !safe_relative(value) || !is_bundled_path(path, media, extension) {
        return Err(LibraryError::UnsafePath(path.into()));
    }
    let path = dir.join(path);
    check_path(&path, false)?;
    Ok(path)
}

fn safe_relative(value: &str) -> bool {
    !value.contains(['\\', ':', '\0'])
        && value
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
}

fn asset_error(error: LibraryError, field: &str, name: &str) -> LibraryError {
    match error {
        LibraryError::Io { ref source, .. } if source.kind() == io::ErrorKind::NotFound => {
            missing(field, name)
        }
        error => error,
    }
}

fn missing(field: &str, name: &str) -> LibraryError {
    LibraryError::MissingAsset {
        field: field.into(),
        name: name.into(),
    }
}

pub(super) fn fresh_leaf(taken: &mut BTreeSet<String>, base: &str, extension: &str) -> String {
    let base = slug(base);
    // Always use a safe stem, including for Windows device names such as NUL and COM1.
    (1..)
        .map(|n| numbered_leaf("n-", &base, n, extension))
        .find(|leaf| taken.insert(leaf.clone()))
        .unwrap()
}

fn track_closure(source: &Project, tracks: &[String]) -> Result<Project> {
    let mut included = BTreeSet::new();
    let mut returns = BTreeSet::new();
    let mut pending = tracks.to_vec();
    while let Some(name) = pending.pop() {
        if !included.insert(name.clone()) {
            continue;
        }
        let track = source
            .tracks
            .get(&name)
            .ok_or_else(|| missing("tracks", &name))?;
        pending.extend(
            track
                .instrument
                .iter()
                .chain(&track.fx)
                .filter_map(|fx| fx.sidechain.clone()),
        );
        for send in track.sends.keys() {
            if returns.insert(send.clone()) {
                let bus = source
                    .returns
                    .get(send)
                    .ok_or_else(|| missing("sends", send))?;
                pending.extend(bus.fx.iter().filter_map(|fx| fx.sidechain.clone()));
            }
        }
    }
    let mut order: Vec<_> = source
        .order
        .iter()
        .filter(|name| included.contains(*name))
        .cloned()
        .collect();
    for name in &included {
        if !order.contains(name) {
            order.push(name.clone());
        }
    }
    Ok(Project {
        tempo_bpm: source.tempo_bpm,
        time_signature: source.time_signature,
        key: source.key.clone(),
        light: source.light,
        alive: source.alive,
        warp: source.warp,
        warp_bars: source.warp_bars,
        field_gravity: source.field_gravity,
        tide: source.tide.clone(),
        links: source
            .links
            .iter()
            .filter(|link| included.contains(&link.from) && included.contains(&link.to))
            .cloned()
            .collect(),
        tracks: included
            .iter()
            .map(|name| (name.clone(), source.tracks[name].clone()))
            .collect(),
        order,
        return_order: source
            .ordered_returns()
            .filter(|name| returns.contains(*name))
            .cloned()
            .collect(),
        returns: returns
            .iter()
            .map(|name| (name.clone(), source.returns[name].clone()))
            .collect(),
        ..Project::default()
    })
}

pub(super) fn each_device_mut(project: &mut Project) -> impl Iterator<Item = &mut Device> {
    project
        .tracks
        .values_mut()
        .flat_map(|track| track.instrument.iter_mut().chain(&mut track.fx))
        .chain(project.returns.values_mut().flat_map(|bus| &mut bus.fx))
        .chain(&mut project.master.fx)
}

pub(super) fn sound_references(
    project: &Project,
    sounds: &BTreeMap<String, Sound>,
    craft: Option<&SoundCraftSpec>,
    include_clips: bool,
) -> BTreeMap<String, String> {
    let mut refs = BTreeMap::new();
    for (path, device) in project.devices() {
        if let Some(sound) = &device.sound {
            refs.insert(sound.clone(), format!("{path}.sound"));
        }
        for (pad, params) in &device.pads {
            refs.insert(params.sound.clone(), format!("{path}.pads.{pad}.sound"));
        }
        for (index, corner) in device.corners.iter().enumerate() {
            if sounds.contains_key(corner) || Archetype::from_key(corner).is_none() {
                refs.insert(corner.clone(), format!("{path}.corners[{index}]"));
            }
        }
    }
    if include_clips {
        for (name, track) in &project.tracks {
            for (index, clip) in track.clips.iter().enumerate() {
                if let Clip::Audio(clip) = clip {
                    refs.insert(
                        clip.sound.clone(),
                        format!("tracks.{name}.clips[{index}].sound"),
                    );
                }
            }
        }
    }
    if let Some(craft) = craft {
        for (field, name) in [
            ("sample_name", &craft.sample_name),
            ("voice_sample_name", &craft.voice_sample_name),
        ] {
            if let Some(name) = name {
                refs.insert(name.clone(), format!("craft.{field}"));
            }
        }
        for (index, corner) in craft.chimera_corners.iter().enumerate() {
            if sounds.contains_key(corner) || Archetype::from_key(corner).is_none() {
                refs.insert(corner.clone(), format!("craft.chimera_corners[{index}]"));
            }
        }
    }
    refs
}

pub(super) fn rig_references(
    project: &Project,
    craft: Option<&SoundCraftSpec>,
) -> BTreeMap<String, String> {
    let stock = |name: &str| {
        builtin_rig_keys().contains(&name)
            || builtin_rig_names()
                .iter()
                .any(|display| display.eq_ignore_ascii_case(name))
    };
    let mut refs = BTreeMap::new();
    for (path, device) in project.devices() {
        if device.kind == "neural_amp" {
            for (field, model) in [("model_a", &device.model_a), ("model_b", &device.model_b)] {
                if let Some(model) = model.as_ref().filter(|name| !stock(name)) {
                    refs.insert(model.clone(), format!("{path}.{field}"));
                }
            }
        }
    }
    if let Some(craft) = craft.filter(|craft| craft.amp_enabled) {
        for (field, amp) in [("amp_a", &craft.amp_a), ("amp_b", &craft.amp_b)] {
            if !amp.is_empty() && !stock(amp) {
                refs.insert(amp.clone(), format!("craft.{field}"));
            }
        }
    }
    refs
}

pub(super) fn rewrite_rigs(
    project: &mut Project,
    craft: Option<&mut SoundCraftSpec>,
    names: &BTreeMap<String, String>,
) {
    for device in each_device_mut(project) {
        for model in [&mut device.model_a, &mut device.model_b]
            .into_iter()
            .flatten()
        {
            remap(model, names);
        }
    }
    if let Some(craft) = craft {
        remap(&mut craft.amp_a, names);
        remap(&mut craft.amp_b, names);
    }
}

pub(super) fn remap(name: &mut String, names: &BTreeMap<String, String>) {
    if let Some(replacement) = names.get(name) {
        name.clone_from(replacement);
    }
}

fn clip_span(clip: &Clip) -> (f64, f64) {
    match clip {
        Clip::Audio(clip) => (clip.start_beats, clip.length_beats),
        Clip::Notes(clip) => (clip.start_beats, clip.length_beats),
    }
}

fn cut_project(
    dir: &Path,
    project: &mut Project,
    assets: &Assets,
    craft: Option<&SoundCraftSpec>,
    (start, end): (f64, f64),
    leaves: &mut BTreeSet<String>,
) -> Result<()> {
    let tempo = project.tempo_bpm;
    let max_frame = (1_u64 << 53) - 1;
    if frame_at(end, tempo) > max_frame || frame_at(end - start, tempo) == 0 {
        return Err(LibraryError::InvalidInput(
            "Beat range must cover at least one frame within the timeline".into(),
        ));
    }
    let mut tracks = BTreeMap::new();
    let mut additional_sounds = BTreeMap::new();
    for (name, source) in &project.tracks {
        let mut track = source.clone();
        track.clips.clear();
        for (index, clip) in source.clips.iter().enumerate() {
            let (at, length) = clip_span(clip);
            let stop = at + length;
            let lo = at.max(start);
            let hi = stop.min(end);
            let next_at = lo - start;
            let next_length = hi - lo;
            if frame_at(hi, tempo) <= frame_at(lo, tempo)
                || frame_at(next_at + next_length, tempo) <= frame_at(next_at, tempo)
            {
                continue;
            }

            let next = match clip {
                Clip::Audio(c) if at < start || stop > end => {
                    // A plain source offset cannot represent cuts into reversed, fitted or
                    // repeating audio. Keep the audible clip region as a fresh source.
                    let frames = audio_cut(project, assets, name, index, (lo, hi))
                        .map_err(LibraryError::InvalidProject)?;
                    let base = slug(&format!("{name}-cut-{}", index + 1));
                    let sound_name = (1..)
                        .map(|n| numbered_leaf("", &base, n, ""))
                        .find(|n| {
                            !project.sounds.contains_key(n) && !additional_sounds.contains_key(n)
                        })
                        .unwrap();
                    let leaf = fresh_leaf(leaves, &sound_name, ".wav");
                    let file = format!("sounds/{leaf}");
                    write_audio(&dir.join(&file), frames)?;
                    additional_sounds.insert(
                        sound_name.clone(),
                        Sound {
                            file,
                            ..project.sounds[&c.sound].clone()
                        },
                    );
                    Clip::Audio(AudioClip {
                        start_beats: next_at,
                        length_beats: next_length,
                        sound: sound_name,
                        ..AudioClip::default()
                    })
                }
                Clip::Audio(c) => Clip::Audio(AudioClip {
                    start_beats: next_at,
                    ..c.clone()
                }),
                Clip::Notes(c) if at < start || stop > end => {
                    track.clips.extend(
                        cut_notes(c, lo, hi, start, tempo)?
                            .into_iter()
                            .map(Clip::Notes),
                    );
                    continue;
                }
                Clip::Notes(c) => Clip::Notes(NoteClip {
                    start_beats: next_at,
                    ..c.clone()
                }),
            };
            track.clips.push(next);
        }
        let instrument = track.instrument.as_ref();
        let fx = &track.fx;
        let sends = &track.sends;
        cut_lanes(&mut track.automation, start, end, tempo, |target| {
            resolve_target(target, instrument, fx, sends).is_ok_and(|(_, p)| p.is_discrete())
        });
        tracks.insert(name.clone(), track);
    }
    project.tracks = tracks;
    project.sounds.extend(additional_sounds);
    let refs = sound_references(project, &project.sounds, craft, true);
    let mut used = BTreeMap::new();
    for (name, sound) in std::mem::take(&mut project.sounds) {
        if refs.contains_key(&name) {
            used.insert(name, sound);
        } else {
            // Generated leaves are unique, even when source sounds shared a file.
            let file = dir.join(&sound.file);
            at(&file, fs::remove_file(&file))?;
        }
    }
    project.sounds = used;
    for bus in project.returns.values_mut() {
        cut_lanes(&mut bus.automation, start, end, tempo, |target| {
            resolve_target(target, None, &bus.fx, &BTreeMap::new())
                .is_ok_and(|(_, p)| p.is_discrete())
        });
    }
    if !project.tide.is_empty() {
        let first = TidePoint {
            beat: 0.0,
            value: tide_value(&project.tide, start),
            snap: false,
        };
        let last = TidePoint {
            beat: end - start,
            value: tide_value(&project.tide, end),
            snap: false,
        };
        project
            .tide
            .retain(|point| point.beat > start && point.beat < end);
        for point in &mut project.tide {
            point.beat -= start;
        }
        project.tide.insert(0, first);
        project.tide.push(last);
        project.tide.dedup_by(|later, earlier| {
            let same = frame_at(later.beat, tempo) == frame_at(earlier.beat, tempo);
            if same {
                std::mem::swap(later, earlier);
            }
            same
        });
    }
    Ok(())
}

fn cut_notes(clip: &NoteClip, lo: f64, hi: f64, zero: f64, tempo: f64) -> Result<Vec<NoteClip>> {
    use std::fmt::Write;
    let notes = parse_tuned_notes(&clip.notes).map_err(LibraryError::InvalidProject)?;
    let fragment = |base: f64, from: f64, to: f64| {
        let start_beats = from - zero;
        if frame_at(to - zero, tempo) <= frame_at(start_beats, tempo) {
            return None;
        }
        let mut score = String::new();
        for note in &notes {
            let note_start = base + note.start_beats;
            let start = note_start.max(from) - from;
            let stop = (note_start + note.length_beats).min(to) - from;
            if frame_at(start_beats + stop, tempo) > frame_at(start_beats + start, tempo) {
                let cut = crate::TunedNote {
                    start_beats: start,
                    length_beats: stop - start,
                    ..*note
                };
                writeln!(&mut score, "{}", cut.to_line()).unwrap();
            }
        }
        Some(NoteClip {
            start_beats,
            length_beats: to - from,
            notes: score,
            loop_beats: None,
        })
    };
    let origin = clip.start_beats;
    let Some(period) = clip.loop_beats else {
        return Ok(fragment(origin, lo, hi).into_iter().collect());
    };
    let first_lap = ((lo - origin) / period).floor();
    let first_boundary = (origin + (((lo - origin) / period).ceil()) * period).max(lo);
    let last_boundary = (origin + (((hi - origin) / period).floor()) * period).min(hi);
    if last_boundary < first_boundary {
        return Ok(fragment(origin + first_lap * period, lo, hi)
            .into_iter()
            .collect());
    }
    // Preserve the repeating middle as a loop, expanding only the two partial laps.
    let mut clips = Vec::new();
    clips.extend(fragment(origin + first_lap * period, lo, first_boundary));
    if frame_at(last_boundary - zero, tempo) > frame_at(first_boundary - zero, tempo) {
        clips.push(NoteClip {
            start_beats: first_boundary - zero,
            length_beats: last_boundary - first_boundary,
            ..clip.clone()
        });
    }
    clips.extend(fragment(last_boundary, last_boundary, hi));
    Ok(clips)
}

fn cut_lanes(
    lanes: &mut Automation,
    start: f64,
    end: f64,
    tempo: f64,
    discrete: impl Fn(&str) -> bool,
) {
    lanes.retain(|target, points| {
        let sample = |beat: f64| {
            let i = points.partition_point(|(at, _)| *at <= beat);
            let (lo, value) = points.get(i.checked_sub(1)?)?;
            let Some((hi, Setting::Number(next))) = points.get(i) else {
                return Some(value.clone());
            };
            if let Setting::Number(value) = value
                && !discrete(target)
            {
                return Some(Setting::Number(
                    value + (next - value) * ((beat - lo) / (hi - lo)),
                ));
            }
            Some(value.clone())
        };
        let first = sample(start);
        let last = (!discrete(target) && points.iter().any(|(beat, _)| *beat > end))
            .then(|| sample(end))
            .flatten();
        points.retain(|(beat, _)| *beat > start && *beat <= end);
        for (beat, _) in points.iter_mut() {
            *beat -= start;
        }
        if let Some(first) = first
            && points
                .first()
                .is_none_or(|(beat, _)| frame_at(*beat, tempo) > 0)
        {
            points.insert(0, (0.0, first));
        }
        if let Some(last) = last
            && points
                .last()
                .is_none_or(|(beat, _)| frame_at(end - start, tempo) > frame_at(*beat, tempo))
        {
            points.push((end - start, last));
        }
        points.dedup_by(|later, earlier| {
            let same = frame_at(later.0, tempo) == frame_at(earlier.0, tempo);
            if same {
                std::mem::swap(later, earlier);
            }
            same
        });
        !points.is_empty()
    });
}
