use crate::{
    Event, Result, StudioAction, Update,
    project::{Draft, Measure, Replacement, SoundOptions, SoundRequest},
};
use nada_gen::{GeneratedSound, GenerationRequest};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

fn definition(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name, "description": description, "eager_input_streaming": true,
        "input_schema": {
            "type": "object", "properties": properties,
            "required": required, "additionalProperties": false,
        },
    })
}

pub(crate) fn definitions() -> Value {
    json!([
        definition(
            "read_project",
            "Returns the current draft, including changes from earlier tools.",
            json!({}),
            &[]
        ),
        definition(
            "write_project",
            "Validate and replace the entire draft with this TOML document. Returns all validation problems on failure.",
            json!({
                "text": {"type":"string"},
            }),
            &["text"]
        ),
        definition(
            "edit_project",
            "Apply exact replacements in order. Each old string must occur exactly once at that step. If any replacement or validation fails, the draft stays as it was.",
            json!({
                "replacements": {"type":"array","minItems":1,"items":{
                    "type":"object","properties":{"old":{"type":"string","minLength":1},"new":{"type":"string"}},
                    "required":["old","new"],"additionalProperties":false,
                }},
            }),
            &["replacements"]
        ),
        definition(
            "make_sound",
            "Spend provider credits to generate raw material and add it to the draft as a named sound. Text needs no source, transform and sketch need one, blend needs two, variations take zero or one. Sources are names from [sounds]; for sketch use the musician's recorded hum or beatbox. The returned seconds and MIDI root describe the saved WAV. To hear the sound in the arrangement, place or play it in a separate edit.",
            json!({
                "mode": {"type":"string","enum":["text","transform","blend","sketch","variations"]},
                "name": {"type":"string"},
                "prompt": {"type":"string"},
                "seconds": {"type":"number","minimum":0.5,"maximum":380},
                "loop": {"type":"boolean","description":"Fit a seamless loop in whole project bars."},
                "sources": {"type":"array","items":{"type":"string"},"maxItems":2},
                "strength": {"type":"number","minimum":0,"maximum":1,"description":"For transform or blend (default 0.5), sketch (0.35), or variations with a source (0.20)."},
                "count": {"type":"integer","minimum":1,"maximum":255,"description":"For variations. Each generation costs credits. Default 3."},
                "provider": {"type":"string","enum":["auto","stability","elevenlabs","fal","lyria"]},
                "seed": {"type":"integer","minimum":0,"maximum":4294967294u32,"description":"Use a previous Stability seed to repeat a take. Zero chooses a seed."},
                "fit_key": {"type":"boolean","default":false,"description":"Fit to the project key when requested. Otherwise preserve free pitch."},
                "blend_ratio": {"type":"number","minimum":0,"maximum":1,"description":"In blend mode, 0 favors the first source and 1 the second. Default 0.5."},
                "density": {"type":"number","minimum":0,"maximum":1,"description":"Lyria musical density."},
                "brightness": {"type":"number","minimum":0,"maximum":1,"description":"Lyria timbral brightness."},
                "pitch_shift_semitones": {"type":"number","minimum":-48,"maximum":48,"description":"Intentional pitch warp in semitones. Fractional values are allowed."},
            }),
            &["mode", "name", "prompt"]
        ),
        definition(
            "measure",
            "Measure stereo sample peak, true peak, loudness, crest factor, width and band power from the draft's mix or one track. Give compare_track to measure a second track over the same range and see where their bands overlap, for masking. Range is absolute quarter-note beats, start inclusive and end exclusive. Omit the range for the whole arrangement and tail.",
            json!({
                "track": {"type":"string"},
                "compare_track": {"type":"string"},
                "start": {"type":"number","minimum":0},
                "end": {"type":"number","minimum":0},
            }),
            &[]
        ),
        definition(
            "control_studio",
            "Control the Nada Shesha DAW interface, workflow, transport, AI mastering, and export directly from Agent Nada. Combine freely with edit_project / write_project / make_sound and a conversational reply in the same turn.",
            json!({
                "mode": {"type":"string","enum":["guide","studio","kweek"],"description":"Switch workspace while keeping the arrangement intact."},
                "view": {"type":"string","enum":["arrangement","field","mixer"],"description":"Switch the Studio main view (Canvas arrangement, Field orbital warp, or Mixer)."},
                "editor": {"type":"string","enum":["devices","notes","conversation","paint"],"description":"Open a Studio editor tab, or use conversation to open Agent Nada."},
                "select_track": {"type":"string","description":"Select a track by name, 'master', or 'return:<name>'."},
                "guide_focus": {"type":"string","description":"Focus a Guide step or tool ('spark','arrangement','voice','field','master','warp','cadence','next','prev','blueprint', or any instrument/effect name like 'reverb','mirror','guitar','kala')."},
                "mentor_level": {"type":"string","enum":["verkenner","bouwer","alchemist"],"description":"Set the adaptive Guide mentor level."},
                "stillness": {"type":"boolean","description":"Enter or exit full-screen Stillness listening mode."},
                "sounds_panel": {"type":"boolean","description":"Show or hide the Sounds library panel in Studio mode."},
                "show_tide": {"type":"boolean","description":"Show or hide the Structure <-> Chaos Tide lane on the timeline."},
                "show_visuals": {"type":"boolean","description":"Show or hide Klankbeeld charts above the active workspace."},
                "transport": {"type":"string","enum":["play","stop","toggle"],"description":"Start, stop, or toggle playback."},
                "seek_beat": {"type":"number","minimum":0,"description":"Jump playhead to an absolute quarter-note beat (bar 1 = 0, bar N = (N-1)*4 in 4/4)."},
                "loop_enabled": {"type":"boolean","description":"Turn loop playback on or off."},
                "loop_start_beat": {"type":"number","minimum":0,"description":"Set loop start in quarter-note beats."},
                "loop_end_beat": {"type":"number","minimum":0.25,"description":"Set loop end in quarter-note beats."},
                "boldness": {"type":"string","enum":["subtle","bold","strange"],"description":"Change assistant boldness."},
                "ai_master": {"type":"string","enum":["streaming","club","vinyl","cinema"],"description":"Run AI Master analysis and open a live Before/After preview."},
                "export": {"type":"string","enum":["dialog","wav_32","wav_24","wav_16","mp3","stems"],"description":"Open the export dialog or immediately export WAV, 320 kbps MP3, or stems."},
                "export_range": {"type":"string","enum":["full","loop"],"description":"Export the full piece or only the current loop range."},
                "export_path": {"type":"string","description":"Optional filename or path for immediate export."},
                "whole_song_arc": {"type":"boolean","description":"Apply a complete 48-bar 5-section arc with living gain_db and filter automation."},
                "undo": {"type":"boolean","description":"Undo the last project revision."},
                "redo": {"type":"boolean","description":"Redo the last undone project revision."},
                "open_settings": {"type":"boolean","description":"Open the Studio settings & API keys dialog."},
                "new_project": {"type":"boolean","description":"Start a clean blank project."},
                "pulse_mode": {"type":"boolean","description":"Switch between Pulse mode (true: BPM/bars/grid) and Free time (false: seconds)."},
                "snap": {"type":"boolean","description":"Enable or disable quarter-beat grid snapping."},
                "metronome": {"type":"boolean","description":"Enable or disable playback metronome click."},
                "follow": {"type":"boolean","description":"Enable or disable timeline follow-playhead scrolling."},
                "draw_tool": {"type":"boolean","description":"Enable or disable the timeline draw tool."},
                "arm_track": {"type":"string","description":"Arm a track by name for recording, or pass empty string to disarm."},
                "record": {"type":"string","enum":["notes","audio","sketch","stop"],"description":"Start recording notes, audio, or a voice sketch, or stop active recording."},
                "monitoring": {"type":"boolean","description":"Enable or disable live audio input monitoring."},
                "capture_remainder": {"type":"boolean","description":"Freeze the last 4 seconds of sounding audio into a project sound."},
                "start_blueprint": {"type":"string","description":"Start a tailored Guide Song Blueprint from a creative vision prompt."},
                "clear_chat": {"type":"boolean","description":"Clear the chat conversation while keeping the musical piece intact."},
                "preview_decision": {"type":"string","enum":["keep","discard","before","after"],"description":"Keep, discard, or audition Before/After on the active preview draft."},
                "loop_section": {"type":"string","description":"Loop and seek to a named section in the project."},
                "field_auto_weave": {"type":"boolean","description":"Connect tracks in the Field with STFT Sound & Cadence warp, gravity, and orbits."},
                "show_automation": {"type":"string","description":"Show an automation lane on the timeline (e.g. 'gain_db', 'instrument.cutoff_hz', or 'track:param')."},
                "open_sound_maker": {"type":"string","enum":["text","transform","blend","sketch","variations"],"description":"Open the Sound Maker drawer in the requested generation mode."},
                "open_songkits": {"type":"boolean","description":"Open or close the 15-artist Songkits Blender interface."},
                "blend_songkits": {"type":"array","items":{"type":"string"},"minItems":1,"maxItems":3,"description":"Blend 1 to 3 Songkits by slug or artist/song name (e.g. ['thievery_la_femme','hendrix_little_wing','miles_davis','shpongle_star_banner'])."},
                "add_perc_ensemble": {"type":"string","enum":["indian_sacred","neural_swarm","western_studio","alien_shots"],"description":"Add a 2-track Field-linked percussion ensemble (Indian Sacred Tabla+Kala, Transforming Neural Swarm, Western Studio acoustic kit, or never-existed Alien Percussion Shots)."},
            }),
            &[]
        ),
    ])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    draft: &mut Draft<'_>,
    studio_actions: &mut Vec<StudioAction>,
    block: &Value,
    input_error: Option<&str>,
    provider_label: &str,
    secret_key: &str,
    generate: &impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
    emit: &mut impl FnMut(Update),
) -> Result<Value> {
    let id = block["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("{provider_label} sent a tool call without an ID."))?;
    let name = block["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("{provider_label} sent a tool call without a name."))?;
    let input = &block["input"];
    let sound_name = input["name"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default();
    let label = match name {
        "read_project" => "Reading the draft".into(),
        "write_project" | "edit_project" => "Checking project changes".into(),
        "make_sound" if input["seconds"].is_number() => {
            format!("Making sound: {sound_name}, {} s", input["seconds"])
        }
        "make_sound" => format!("Making sound: {sound_name}"),
        "measure" => match input["compare_track"].as_str() {
            Some(other) => format!(
                "Comparing {} with {other}",
                input["track"].as_str().unwrap_or("the mix")
            ),
            None => format!("Measuring {}", input["track"].as_str().unwrap_or("the mix")),
        },
        "control_studio" => "Controlling Nada Shesha DAW".into(),
        _ => "Checking a tool call".into(),
    };
    emit(Event::ToolStarted(label).into());
    let result = input_error.map_or_else(
        || execute(draft, studio_actions, name, input, generate),
        |error| Err(error.into()),
    );
    Ok(match result {
        Ok((content, progress)) => {
            let content = crate::messages::redact(&content, secret_key);
            let progress = crate::messages::redact(&progress, secret_key);
            emit(Event::ToolFinished(progress).into());
            json!({"type":"tool_result","tool_use_id":id,"content":content})
        }
        Err(error) => {
            let error = crate::messages::redact(&error, secret_key);
            emit(
                Event::ToolFinished(format!(
                    "Tool returned an error: {}",
                    error.lines().next().unwrap_or_default()
                ))
                .into(),
            );
            json!({"type":"tool_result","tool_use_id":id,"content":error,"is_error":true})
        }
    })
}

fn execute(
    draft: &mut Draft<'_>,
    studio_actions: &mut Vec<StudioAction>,
    name: &str,
    input: &Value,
    generate: &impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
) -> Result<(String, String)> {
    match name {
        "read_project" => {
            let _: Empty = parse(input)?;
            Ok((draft.text.clone(), "Read the draft".into()))
        }
        "write_project" => {
            let Write { text } = parse(input)?;
            draft.replace(text)?;
            Ok((
                "Project draft validated.".into(),
                format!("Replaced the draft with {} bytes", draft.text.len()),
            ))
        }
        "edit_project" => {
            let Edit { replacements } = parse(input)?;
            let count = replacements.len();
            draft.edit(replacements)?;
            Ok((
                "Project draft validated.".into(),
                format!("Applied {count} exact replacements to the draft"),
            ))
        }
        "make_sound" => {
            let MakeSound { options, request } = parse(input)?;
            let request: SoundRequest = parse(&Value::Object(request))?;
            let results = draft.make_sound(request, options, generate)?;
            let names = results
                .iter()
                .map(|result| result.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Ok((
                serde_json::to_string(&results).map_err(|e| e.to_string())?,
                format!("Added {names} to the draft"),
            ))
        }
        "measure" => Ok((
            draft.measure(parse::<Measure>(input)?)?,
            "Measured the draft".into(),
        )),
        "control_studio" => {
            let (action, summary) = studio_action(input)?;
            studio_actions.push(action);
            Ok((
                format!("Studio control queued: {summary}."),
                format!("Studio: {summary}"),
            ))
        }
        _ => Err("Unknown tool.".into()),
    }
}

pub(crate) fn studio_action(input: &Value) -> Result<(StudioAction, String)> {
    let action = parse(input)?;
    let summary = validate_studio_action(&action)?;
    Ok((action, summary))
}

fn validate_studio_action(action: &StudioAction) -> Result<String> {
    let mut parts = Vec::new();
    if let Some(mode) = &action.mode {
        if !matches!(mode.as_str(), "guide" | "studio" | "kweek") {
            return Err("mode must be 'guide', 'studio', or 'kweek'.".into());
        }
        parts.push(format!("mode={mode}"));
    }
    if let Some(view) = &action.view {
        if !matches!(view.as_str(), "arrangement" | "field" | "mixer") {
            return Err("view must be 'arrangement', 'field', or 'mixer'.".into());
        }
        parts.push(format!("view={view}"));
    }
    if let Some(editor) = &action.editor {
        if !matches!(
            editor.as_str(),
            "devices" | "notes" | "conversation" | "paint"
        ) {
            return Err("editor must be 'devices', 'notes', 'conversation', or 'paint'.".into());
        }
        parts.push(format!("editor={editor}"));
    }
    if let Some(track) = &action.select_track {
        parts.push(format!("select={track}"));
    }
    if let Some(focus) = &action.guide_focus {
        parts.push(format!("guide_focus={focus}"));
    }
    if let Some(lvl) = &action.mentor_level {
        if !matches!(lvl.as_str(), "verkenner" | "bouwer" | "alchemist") {
            return Err("mentor_level must be 'verkenner', 'bouwer', or 'alchemist'.".into());
        }
        parts.push(format!("mentor={lvl}"));
    }
    if let Some(still) = action.stillness {
        parts.push(format!("stillness={still}"));
    }
    if let Some(sounds) = action.sounds_panel {
        parts.push(format!("sounds={sounds}"));
    }
    if let Some(tide) = action.show_tide {
        parts.push(format!("tide={tide}"));
    }
    if let Some(visuals) = action.show_visuals {
        parts.push(format!("klankbeeld={visuals}"));
    }
    if let Some(tr) = &action.transport {
        if !matches!(tr.as_str(), "play" | "stop" | "toggle") {
            return Err("transport must be 'play', 'stop', or 'toggle'.".into());
        }
        parts.push(format!("transport={tr}"));
    }
    if let Some(beat) = action.seek_beat {
        if !beat.is_finite() || beat < 0.0 {
            return Err("seek_beat must be >= 0.".into());
        }
        parts.push(format!("seek={beat:.1}"));
    }
    if let Some(le) = action.loop_enabled {
        parts.push(format!("loop={le}"));
    }
    if let Some(s) = action.loop_start_beat
        && (!s.is_finite() || s < 0.0)
    {
        return Err("loop_start_beat must be >= 0.".into());
    }
    if let Some(e) = action.loop_end_beat
        && (!e.is_finite() || e <= 0.0)
    {
        return Err("loop_end_beat must be > 0.".into());
    }
    match (action.loop_start_beat, action.loop_end_beat) {
        (Some(s), Some(e)) => {
            if e <= s {
                return Err("loop_end_beat must be greater than loop_start_beat.".into());
            }
            parts.push(format!("loop_range={s:.1}..{e:.1}"));
        }
        (Some(s), None) => parts.push(format!("loop_start={s:.1}")),
        (None, Some(e)) => parts.push(format!("loop_end={e:.1}")),
        (None, None) => {}
    }
    if let Some(b) = &action.boldness {
        if !matches!(b.as_str(), "subtle" | "bold" | "strange") {
            return Err("boldness must be 'subtle', 'bold', or 'strange'.".into());
        }
        parts.push(format!("boldness={b}"));
    }
    if let Some(m) = &action.ai_master {
        if !matches!(m.as_str(), "streaming" | "club" | "vinyl" | "cinema") {
            return Err("ai_master must be 'streaming', 'club', 'vinyl', or 'cinema'.".into());
        }
        parts.push(format!("ai_master={m}"));
    }
    if let Some(exp) = &action.export {
        if !matches!(
            exp.as_str(),
            "dialog" | "wav_32" | "wav_24" | "wav_16" | "mp3" | "stems"
        ) {
            return Err(
                "export must be 'dialog', 'wav_32', 'wav_24', 'wav_16', 'mp3', or 'stems'.".into(),
            );
        }
        parts.push(format!("export={exp}"));
    }
    if let Some(range) = &action.export_range {
        if !matches!(range.as_str(), "full" | "loop") {
            return Err("export_range must be 'full' or 'loop'.".into());
        }
        parts.push(format!("export_range={range}"));
    }
    if action.whole_song_arc == Some(true) {
        parts.push("whole_song_arc".into());
    }
    if action.undo == Some(true) {
        parts.push("undo".into());
    }
    if action.redo == Some(true) {
        parts.push("redo".into());
    }
    if action.open_settings == Some(true) {
        parts.push("settings".into());
    }
    if action.new_project == Some(true) {
        parts.push("new_project".into());
    }
    if let Some(p) = action.pulse_mode {
        parts.push(format!("pulse={p}"));
    }
    if let Some(s) = action.snap {
        parts.push(format!("snap={s}"));
    }
    if let Some(m) = action.metronome {
        parts.push(format!("metronome={m}"));
    }
    if let Some(f) = action.follow {
        parts.push(format!("follow={f}"));
    }
    if let Some(d) = action.draw_tool {
        parts.push(format!("draw_tool={d}"));
    }
    if let Some(arm) = &action.arm_track {
        parts.push(format!("arm={arm}"));
    }
    if let Some(rec) = &action.record {
        if !matches!(rec.as_str(), "notes" | "audio" | "sketch" | "stop") {
            return Err("record must be 'notes', 'audio', 'sketch', or 'stop'.".into());
        }
        parts.push(format!("record={rec}"));
    }
    if let Some(mon) = action.monitoring {
        parts.push(format!("monitoring={mon}"));
    }
    if action.capture_remainder == Some(true) {
        parts.push("capture_remainder".into());
    }
    if let Some(bp) = &action.start_blueprint {
        if bp.trim().is_empty() {
            return Err("start_blueprint must not be empty.".into());
        }
        parts.push("start_blueprint".into());
    }
    if action.clear_chat == Some(true) {
        parts.push("clear_chat".into());
    }
    if let Some(dec) = &action.preview_decision {
        if !matches!(dec.as_str(), "keep" | "discard" | "before" | "after") {
            return Err("preview_decision must be 'keep', 'discard', 'before', or 'after'.".into());
        }
        parts.push(format!("preview={dec}"));
    }
    if let Some(sec) = &action.loop_section {
        if sec.trim().is_empty() {
            return Err("loop_section must not be empty.".into());
        }
        parts.push(format!("loop_section={sec}"));
    }
    if action.field_auto_weave == Some(true) {
        parts.push("field_auto_weave".into());
    }
    if let Some(auto) = &action.show_automation {
        if auto.trim().is_empty() {
            return Err("show_automation must not be empty.".into());
        }
        parts.push(format!("show_automation={auto}"));
    }
    if let Some(maker) = &action.open_sound_maker {
        if !matches!(
            maker.as_str(),
            "text" | "transform" | "blend" | "sketch" | "variations"
        ) {
            return Err(
                "open_sound_maker must be 'text', 'transform', 'blend', 'sketch', or 'variations'."
                    .into(),
            );
        }
        parts.push(format!("sound_maker={maker}"));
    }
    if let Some(open) = action.open_songkits {
        parts.push(format!("open_songkits={open}"));
    }
    if let Some(kits) = &action.blend_songkits {
        if kits.is_empty() || kits.len() > 3 {
            return Err("blend_songkits must contain between 1 and 3 Songkit names.".into());
        }
        let mut canonical = Vec::with_capacity(kits.len());
        for k in kits {
            if k.trim().is_empty() {
                return Err("blend_songkits entries must not be empty.".into());
            }
            let Some(id) = nada_core::songkits::SongKitId::parse(k) else {
                let valid = nada_core::songkits::SongKitId::ALL
                    .iter()
                    .map(|id| id.slug())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!(
                    "unknown Songkit {k:?} in blend_songkits; valid Songkits: {valid}."
                ));
            };
            canonical.push(id.slug());
        }
        parts.push(format!("blend_songkits=[{}]", canonical.join(",")));
    }
    if let Some(perc) = &action.add_perc_ensemble {
        if !matches!(
            perc.as_str(),
            "indian_sacred" | "neural_swarm" | "western_studio" | "alien_shots"
        ) {
            return Err(
                "add_perc_ensemble must be 'indian_sacred', 'neural_swarm', 'western_studio', or 'alien_shots'.".into(),
            );
        }
        parts.push(format!("perc_ensemble={perc}"));
    }
    if parts.is_empty() {
        return Err("Provide at least one studio control field.".into());
    }
    Ok(parts.join(", "))
}

fn parse<T: DeserializeOwned>(input: &Value) -> Result<T> {
    let fields = input.as_object().ok_or("Expected a tool input object.")?;
    if fields.values().any(Value::is_null) {
        return Err("Omit optional fields instead of passing null.".into());
    }
    T::deserialize(input).map_err(|e| format!("Invalid tool input: {e}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    replacements: Vec<Replacement>,
}

#[derive(Deserialize)]
struct MakeSound {
    #[serde(flatten)]
    options: SoundOptions,
    // All remaining fields go through SoundRequest's strict parser.
    #[serde(flatten)]
    request: Map<String, Value>,
}
