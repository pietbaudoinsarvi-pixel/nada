use crate::{
    CockpitAction, Event, Result, StudioAction, Update,
    project::{Draft, Measure, Replacement, SoundOptions, SoundRequest, SoundSourceSelection},
};
use nada_core::{
    GuidePlan, Project,
    e8_ontology::ROOT_COUNT,
    library::{
        AssetSource, Library, LibraryFilter, LibraryId, LibraryKind, LibraryOrigin, LoadMode,
        NewEntry, SampleInput,
    },
    nada_yoga::{RAGA_SLUGS, TUNING_SLUGS},
    rigs::CraftTimbre,
    songkits::SongKitId,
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

fn plan_schema() -> Value {
    json!({
        "type":"object", "additionalProperties":false,
        "required":["understood","summary","steps"],
        "properties":{
            "understood":{"type":"string","description":"One warm sentence in Dutch about what you understood."},
            "summary":{"type":"string"},
            "key":{"type":"string","description":"Only include an agreed key."},
            "tempo_bpm":{"type":"number","minimum":20,"maximum":300,"description":"Only include an agreed tempo."},
            "chords":{"type":"array","items":{"type":"string"}},
            "focus":{"type":"string","description":"ID of the step in focus. Omit to start at the first open step."},
            "roles":{"type":"array","description":"Musical parts and their jobs in the piece.","items":{
                "type":"object","additionalProperties":false,
                "required":["id","name","job"],
                "properties":{
                    "id":{"type":"string","description":"Unique stable part slug, e.g. bas or nacht_synth."},
                    "name":{"type":"string","description":"The part's display name in Dutch."},
                    "job":{"type":"string","description":"What the part contributes musically, in plain Dutch."},
                    "track":{"type":"string","description":"Name of the linked project track, once there is one."},
                },
            }},
            "steps":{"type":"array","minItems":1,"items":{
                "type":"object","additionalProperties":false,
                "required":["id","title","task","workform"],
                "properties":{
                    "id":{"type":"string","description":"Stable step slug. Reuse it when revising the step."},
                    "title":{"type":"string"}, "task":{"type":"string"},
                    "workform":{"type":"string","enum":["chords","sound","groove","voice","arrangement","field","paint","master","custom"]},
                    "role":{"type":"string","description":"ID of the part in plan.roles that this step works on."},
                    "choice":{"type":"string","description":"The choice already made by the musician. Omit until chosen."},
                    "skipped":{"type":"boolean"},
                },
            }},
        },
    })
}

fn module_schema() -> Value {
    json!({
        "type":"object", "additionalProperties":false,
        "description":"Offer one interactive Guide module when the musician can choose by ear.",
        "required":["workform"],
        "properties":{
            "workform":{"type":"string","enum":["arrangement","chords","sound","groove","voice","master","field","paint","custom"],"description":"The Guide workform to offer."},
            "role":{"type":"string","description":"For sound, use a part ID from plan.roles when the plan has parts."},
            "offer":{"type":"string","description":"A short, musically concrete introduction in Dutch without em dashes."},
        },
    })
}

fn sound_schema() -> Value {
    json!({
        "type":"object", "additionalProperties":false,
        "properties":{
            "soul":{"type":"string","description":"A Soul slug, e.g. cannons_hurricane.","enum":SongKitId::ALL.map(SongKitId::slug)},
            "timbre":{"type":"string","enum":CraftTimbre::ALL.map(CraftTimbre::slug)},
            "key":{"type":"string","description":"Note and scale, e.g. D minor or F# dorian."},
            "tempo_bpm":{"type":"number","minimum":20,"maximum":300},
            "e8_root":{"type":"integer","minimum":0,"maximum":ROOT_COUNT - 1},
            "fx_memory":{"type":"boolean"}, "fx_erosion":{"type":"boolean"},
            "fx_mirror":{"type":"boolean"}, "fx_gravity":{"type":"boolean"},
            "warmth":{"type":"number","minimum":0,"maximum":1},
            "grit":{"type":"number","minimum":0,"maximum":1},
            "space":{"type":"number","minimum":0,"maximum":1},
            "reply":{"type":"string","description":"The musician's answer to send when they choose this audible option."},
        },
    })
}

pub(crate) fn definitions() -> Value {
    let origin =
        json!({"type":"string","enum":["kweek","klanklab","studio","opname","paint","agent"]});
    let tags = json!({"type":"array","items":{"type":"string"}});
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
                "plan": plan_schema(),
                "module": module_schema(),
                "sound": sound_schema(),
                "mode": {"type":"string","enum":["guide","studio","kweek"],"description":"Switch workspace while keeping the arrangement intact."},
                "view": {"type":"string","enum":["arrangement","field","mixer"],"description":"Switch the Studio main view (Canvas arrangement, Field orbital warp, or Mixer)."},
                "editor": {"type":"string","enum":["devices","notes","conversation","paint"],"description":"Open a Studio editor tab. Choose devices with select_track to show Vloeibare snaar (scanned) or Klankprisma (prism) in the Rack. Use conversation to open Agent Nada."},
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
                "masters": {"type":"array","items":{"type":"string"},"maxItems":crate::MAX_ACTIVE_MASTERS,"description":"Replace the active Master Lenses with up to 3 names or IDs, e.g. ['js_bach','j_dilla','king_crimson']. Pass [] to clear."},
                "ai_master": {"type":"string","enum":["streaming","club","vinyl","cinema"],"description":"Run AI Master analysis and open a live Before/After preview."},
                "export": {"type":"string","enum":["dialog","wav_32","wav_24","wav_16","mp3","stems"],"description":"Open the export dialog or immediately export WAV, 320 kbps MP3, or stems."},
                "export_range": {"type":"string","enum":["full","loop"],"description":"Export the full piece or only the current loop range."},
                "export_path": {"type":"string","description":"Optional filename or path for immediate export."},
                "set_tuning": {"type":"string","enum":TUNING_SLUGS,"description":"Set project intonation."},
                "set_raga": {"type":"string","enum":RAGA_SLUGS,"description":"Choose the tonal profile."},
                "set_ascent": {"type":"number","minimum":0,"maximum":1,"description":"Set the resonance level."},
                "set_tanpura": {"type":"boolean","description":"Enable or disable the project's ground-tone setting."},
                "apply_sadhana_arc": {"type":"boolean","description":"Build the four-phase Adem-reis and its audible ground-tone track."},
                "mix_breath": {"type":"boolean","description":"Run Klankbalans and offer a Before/After audition in the app."},
                "samavikara":{"type":"string","enum":nada_core::samaveda::SamavikaraOp::ALL.map(|op| op.slug()),"description":"Shape a melody or its breath timing on select_track or the selected track."},
                "chant_school":{"type":"string","enum":nada_core::samaveda::ChantSchool::ALL.map(|s| s.slug()),"description":"Set the piece’s voice contour and tremor."},
                "orbit_rhythm": orbit_schema(),
                "space": space_schema(),
                "listen_mode": {"type":"string","enum":["koptelefoon","speakers"],"description":"Choose the studio listening output while retaining all placements."},
                "room_band": {"type":"string","enum":ROOM_BAND_FEELS,"description":"Place the band in a shared acoustic space that breathes around the lead and offer a Before/After audition in the app."},
                "arrange_shape": {"type":"string","enum":ARRANGE_SHAPES,"description":"Turn the sketch into a multi-section piece with Vormgever and offer a Before/After audition in the app."},
                "finish_mix": {"type":"string","enum":FINISH_STYLES,"description":"Run Klankbalans plus AI Master together in one Before/After audition in the app."},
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
                "preview_decision": {"type":"string","enum":["discard","before","after"],"description":"Discard or audition Before/After on the active preview draft. Keeping a proposal requires the musician to click Keep in PROEF."},
                "loop_section": {"type":"string","description":"Loop and seek to a named section in the project."},
                "field_auto_weave": {"type":"boolean","description":"Connect tracks in the Field with STFT Sound & Cadence warp, gravity, and orbits."},
                "show_automation": {"type":"string","description":"Show an automation lane on the timeline (e.g. 'gain_db', 'instrument.cutoff_hz', or 'track:param')."},
                "open_sound_maker": {"type":"string","enum":["text","transform","blend","sketch","variations"],"description":"Open the Sound Maker drawer in the requested generation mode."},
                "open_songkits": {"type":"boolean","description":"Open or close the Songkits Blender interface."},
                "blend_songkits": {"type":"array","items":{"type":"string"},"minItems":1,"maxItems":3,"description":"Blend 1 to 3 Songkits by slug or artist/song name (e.g. ['king_crimson_discipline','hendrix_little_wing','shpongle_star_banner'])."},
                "add_perc_ensemble": {"type":"string","enum":["indian_sacred","neural_swarm","western_studio","alien_shots"],"description":"Add a 2-track Field-linked percussion ensemble (Indian Sacred Tabla+Kala, Transforming Neural Swarm, Western Studio acoustic kit, or never-existed Alien Percussion Shots)."},
            }),
            &[]
        ),
        definition(
            "browse_library",
            "Find saved creations and samples in the musician's personal Library.",
            json!({
                "query": {"type":"string"},
                "kind": {"type":"string","enum":["creation","sample"]},
                "origin": origin,
                "favorite": {"type":"boolean"},
                "tags": tags
            }),
            &[]
        ),
        definition(
            "save_to_library",
            "Save the current draft as a portable creation, or save one registered sound as a sample.",
            json!({
                "name": {"type":"string"},
                "track": {"type":"string","description":"Optional track in the current draft. Omit for all tracks."},
                "sample": {"type":"string","description":"A sound key in the current draft. Use without track."},
                "origin": origin,
                "detail": {"type":"string"},
                "tags": tags,
                "favorite": {"type":"boolean"},
                "notes": {"type":"string"}
            }),
            &["name"]
        ),
        definition(
            "load_from_library",
            "Add a saved creation, replace a track's rack, or import a saved sample into the draft.",
            json!({
                "id": {"type":"string","description":"The ID returned by browse_library."},
                "mode": {"type":"string","enum":["add_tracks","replace_sound","import_sample"]},
                "track_name": {"type":"string","description":"Required for replace_sound."}
            }),
            &["id", "mode"]
        ),
        definition(
            "drape_songkit",
            "Drape a Soul over the current whole draft. Keeps existing notes, audio clips, and instruments. Applies the Soul's form, resonance, and space as editable settings. Use blend_songkits to add new parts instead.",
            json!({
                "soul": {"type":"string","description":"Songkit name or slug, such as king_crimson_discipline."},
                "strength": {"type":"number","minimum":0,"maximum":1,"description":"Influence strength. Defaults to 1."}
            }),
            &["soul"]
        ),
    ])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    draft: &mut Draft<'_>,
    studio_actions: &mut Vec<StudioAction>,
    context_plan: Option<&GuidePlan>,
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
        "read_project" => "Je stuk bekijken".into(),
        "browse_library" => "Zoeken in je bibliotheek".into(),
        "save_to_library" => "Bewaren in je bibliotheek".into(),
        "load_from_library" => "Klank uit je bibliotheek laden".into(),
        "write_project" | "edit_project" => "Aan je stuk werken".into(),
        "drape_songkit" => "Ziel over het stuk leggen".into(),
        "make_sound" if input["seconds"].is_number() => {
            format!("Klank ‘{sound_name}’ maken ({} s)", input["seconds"])
        }
        "make_sound" => format!("Klank ‘{sound_name}’ maken"),
        "measure" => {
            let track = input["track"].as_str().unwrap_or("de mix");
            match input["compare_track"].as_str() {
                Some(other) => format!("Balans tussen {track} en {other} meten"),
                None => format!("Niveau van {track} meten"),
            }
        }
        "control_studio" => "Je Studio instellen".into(),
        _ => "Bewerking controleren".into(),
    };
    emit(Event::ToolStarted(crate::messages::redact(&label, secret_key)).into());
    let result = input_error.map_or_else(
        || execute(draft, studio_actions, context_plan, name, input, generate),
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
            emit(Event::ToolFinished("Deze bewerking is niet gelukt".into()).into());
            json!({"type":"tool_result","tool_use_id":id,"content":error,"is_error":true})
        }
    })
}

fn execute(
    draft: &mut Draft<'_>,
    studio_actions: &mut Vec<StudioAction>,
    context_plan: Option<&GuidePlan>,
    name: &str,
    input: &Value,
    generate: &impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
) -> Result<(String, String)> {
    match name {
        "browse_library" => browse_library(input),
        "save_to_library" => save_to_library(draft, input),
        "load_from_library" => load_from_library(draft, input),
        "drape_songkit" => {
            let drape: DrapeSongKit = parse(input)?;
            let id = SongKitId::parse(&drape.soul)
                .ok_or_else(|| format!("Unknown Soul {:?}", drape.soul))?;
            draft.drape_songkit(id, drape.strength.unwrap_or(1.0))?;
            Ok((
                format!("Draped {} over the whole project draft.", id.slug()),
                format!(
                    "Ziel {} ligt over het stuk",
                    nada_core::songkits::profile(id).title
                ),
            ))
        }
        "read_project" => {
            let _: Empty = parse(input)?;
            Ok((draft.text.clone(), "Je stuk bekeken".into()))
        }
        "write_project" => {
            let Write { text } = parse(input)?;
            draft.replace(text)?;
            Ok((
                "Project draft validated.".into(),
                "Voorstel gecontroleerd".into(),
            ))
        }
        "edit_project" => {
            let Edit { replacements } = parse(input)?;
            draft.edit(replacements)?;
            Ok((
                "Project draft validated.".into(),
                "Bewerking gecontroleerd".into(),
            ))
        }
        "make_sound" => {
            let MakeSound { options, request } = parse(input)?;
            let request: SoundRequest = parse(&Value::Object(request))?;
            let results =
                draft.make_sound(request, options, SoundSourceSelection::Agent, generate)?;
            let names = results
                .iter()
                .map(|result| result.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Ok((
                serde_json::to_string(&results).map_err(|e| e.to_string())?,
                format!("Klank toegevoegd · {names}"),
            ))
        }
        "measure" => Ok((
            draft.measure(parse::<Measure>(input)?)?,
            "Niveau gemeten".into(),
        )),
        "control_studio" => {
            let (mut action, summary) = studio_action(input)?;
            let requested_keep = action.preview_decision.as_deref() == Some("keep");
            if requested_keep {
                action.preview_decision = None;
            }
            if let Some(plan) = &action.plan {
                draft.set_plan(plan)?;
            } else if let Some(module) = &action.module {
                module.validate(Project::parse(&draft.text)?.plan.as_ref().or(context_plan))?;
            }
            let mut result = if action == StudioAction::default() && requested_keep {
                "The musician keeps the proposal by clicking Behoud in PROEF.".into()
            } else {
                format!("Studio control queued: {summary}.")
            };
            if requested_keep && action != StudioAction::default() {
                result.push_str(" The musician keeps the proposal by clicking Behoud in PROEF.");
            }
            if let Some(ids) = &action.masters {
                let brief = crate::compose_master_prompt(ids);
                result.push_str("\n\n");
                result.push_str(
                    brief
                        .as_deref()
                        .unwrap_or(crate::masters::NO_MASTERS_PROMPT),
                );
            }
            let musical_labels = [
                action.chant_school.map(|s| s.label_nl()),
                action.samavikara.map(|op| op.label_nl()),
                action
                    .room_band
                    .as_deref()
                    .and_then(nada_core::room_band::RoomFeel::from_slug)
                    .map(|p| p.label_nl()),
                action
                    .arrange_shape
                    .as_deref()
                    .and_then(nada_core::arranger::VormBoog::from_slug)
                    .map(|p| p.label_nl()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
            let progress = if musical_labels.is_empty() {
                "Studio-instelling klaargezet".into()
            } else {
                musical_labels.join(" · ")
            };
            // The final draft is authoritative, even if a later tool removes this plan.
            action.plan = None;
            if action != StudioAction::default() {
                studio_actions.push(action);
            }
            Ok((result, progress))
        }
        _ => Err("Unknown tool.".into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrapeSongKit {
    soul: String,
    strength: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowseLibrary {
    query: Option<String>,
    kind: Option<LibraryKind>,
    origin: Option<LibraryOrigin>,
    favorite: Option<bool>,
    #[serde(default)]
    tags: Vec<String>,
}

fn browse_library(input: &Value) -> Result<(String, String)> {
    let BrowseLibrary {
        query,
        kind,
        origin,
        favorite,
        tags,
    } = parse(input)?;
    let (entries, warnings) = Library::open_default()
        .and_then(|library| {
            library.list(&LibraryFilter {
                query,
                kind,
                origin,
                favorite,
                tags,
                has_craft: None,
            })
        })
        .map_err(|error| error.to_string())?;
    let entries: Vec<_> = entries.into_iter().map(|entry| json!({
        "id": entry.id, "name": entry.name, "kind": entry.kind, "origin": entry.origin,
        "detail": entry.detail, "favorite": entry.favorite, "tags": entry.tags, "key": entry.key,
        "tempo_bpm": entry.tempo_bpm, "engine": entry.engine, "duration_s": entry.duration_s,
        "notes": entry.notes
    })).collect();
    Ok((
        json!({"entries": entries, "warnings": warnings}).to_string(),
        "Bibliotheek doorzocht".into(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveToLibrary {
    name: String,
    track: Option<String>,
    sample: Option<String>,
    #[serde(default)]
    origin: LibraryOrigin,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    notes: String,
}

fn save_to_library(draft: &Draft<'_>, input: &Value) -> Result<(String, String)> {
    let SaveToLibrary {
        name,
        track,
        sample,
        origin,
        detail,
        tags,
        favorite,
        notes,
    } = parse(input)?;
    if track.is_some() && sample.is_some() {
        return Err("Choose either a track or a sample to save.".into());
    }
    let project = draft.project_for_library()?;
    let library = Library::open_default().map_err(|error| error.to_string())?;
    let new = NewEntry {
        name,
        origin,
        detail,
        tags,
        favorite,
        notes,
    };
    let entry = if let Some(sample) = sample {
        let sound = project
            .sounds
            .get(&sample)
            .ok_or_else(|| format!("No sound named {sample:?}"))?;
        let path = draft.dir.join(&sound.file);
        library.save_sample(new, SampleInput::File(&path), sound)
    } else {
        let tracks: Vec<_> = track.into_iter().collect();
        library.save_creation(
            new,
            &project,
            &tracks,
            None,
            None,
            AssetSource::from_project(draft.dir),
            None,
        )
    }
    .map_err(|error| error.to_string())?;
    Ok((
        json!({"id":entry.id,"name":entry.name,"kind":entry.kind,"duration_s":entry.duration_s})
            .to_string(),
        format!("{} bewaard in je bibliotheek", entry.name),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum LibraryMode {
    AddTracks,
    ReplaceSound,
    ImportSample,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadFromLibrary {
    id: LibraryId,
    mode: LibraryMode,
    track_name: Option<String>,
}

fn load_from_library(draft: &mut Draft<'_>, input: &Value) -> Result<(String, String)> {
    let LoadFromLibrary {
        id,
        mode,
        track_name,
    } = parse(input)?;
    let mode = match (mode, track_name) {
        (LibraryMode::ReplaceSound, Some(track_name)) => LoadMode::ReplaceTrackSound { track_name },
        (LibraryMode::ReplaceSound, None) => {
            return Err("track_name is required for replace_sound".into());
        }
        (_, Some(_)) => return Err("track_name is only used with replace_sound".into()),
        (LibraryMode::AddTracks, None) => LoadMode::AddTracks,
        (LibraryMode::ImportSample, None) => LoadMode::ImportSample,
    };
    let project = Project::parse(&draft.text)?;
    let library = Library::open_default().map_err(|error| error.to_string())?;
    let (entry, _) = library.get(&id).map_err(|error| error.to_string())?;
    let prepared = library
        .apply(&id, &project, Some(draft.dir), mode)
        .map_err(|error| error.to_string())?;
    let content = json!({
        "id": id, "name": entry.name, "added_tracks": prepared.added_tracks,
        "primary_track": prepared.primary_track, "imported_sound": prepared.imported_sound
    });
    draft.import_library(&project, &prepared)?;
    Ok((
        content.to_string(),
        format!("{} staat klaar om te beluisteren", entry.name),
    ))
}

const ARRANGE_SHAPES: [&str; 4] = ["rustige_reis", "band", "spiraal", "samaveda"];
const ROOM_BAND_FEELS: [&str; 5] = ["hout", "zaal", "mist", "gramageya", "aranyageya"];
const FINISH_STYLES: [&str; 4] = ["streaming", "club", "vinyl", "cinema"];

fn orbit_schema() -> Value {
    json!({
        "type":"object", "additionalProperties":false,
        "description":"Tijdskristal. Shape the selected note clip, or all note clips on select_track. Leave a control out to use its musical default.",
        "properties":{
            "ratio":{"type":"string","enum":nada_core::orbit_rhythm::OrbitRatio::ALL},
            "converge":{"type":"number","minimum":-1,"maximum":1},
            "density":{"type":"number","minimum":0,"maximum":1},
            "collision":{"type":"number","minimum":0,"maximum":1}
        }
    })
}

fn space_schema() -> Value {
    let mut schema = json!({
        "type":"object", "additionalProperties": false, "required":["track"],
        "description":"Place one named track around the listener. Overrides refine the preset or existing position. Use off alone to restore ordinary pan.",
        "properties":{
            "track":{"type":"string"},
            "preset":{"type":"string","enum":nada_core::SpacePreset::ALL},
            "off":{"type":"boolean"}
        }
    });
    for param in nada_core::devices::spec("space")
        .expect("spatial parameter registry")
        .params
    {
        schema["properties"][param.name] = json!({
            "type":"number", "minimum":param.min, "maximum":param.max, "description":param.description
        });
    }
    schema
}

pub(crate) fn studio_action(input: &Value) -> Result<(StudioAction, String)> {
    if let Some(orbit) = input.get("orbit_rhythm") {
        check_action_shape(orbit, &orbit_schema(), "orbit_rhythm")?;
    }
    if let Some(space) = input.get("space") {
        check_action_shape(space, &space_schema(), "space")?;
    }
    if let Some(plan) = input.get("plan") {
        check_action_shape(plan, &plan_schema(), "plan")?;
    }
    if let Some(module) = input.get("module") {
        check_action_shape(module, &module_schema(), "module")?;
    }
    for name in ["sound", "klank"] {
        if let Some(sound) = input.get(name) {
            if name == "klank" && input.get("sound").is_some() {
                return Err("sound: use sound or klank once".into());
            }
            check_action_shape(sound, &sound_schema(), name)?;
        }
    }
    if let Some(masters) = input.get("masters") {
        check_action_shape(
            masters,
            &json!({"type":"array","items":{"type":"string"}}),
            "masters",
        )?;
    }
    for (field, kind) in [
        ("set_tuning", "string"),
        ("set_raga", "string"),
        ("set_ascent", "number"),
        ("set_tanpura", "boolean"),
        ("apply_sadhana_arc", "boolean"),
        ("mix_breath", "boolean"),
        ("room_band", "string"),
        ("arrange_shape", "string"),
        ("finish_mix", "string"),
    ] {
        if let Some(value) = input.get(field) {
            check_action_shape(value, &json!({"type":kind}), field)?;
        }
    }
    for (field, choices) in [
        ("listen_mode", json!(["koptelefoon", "speakers"])),
        (
            "samavikara",
            json!(nada_core::samaveda::SamavikaraOp::ALL.map(|op| op.slug())),
        ),
        (
            "chant_school",
            json!(nada_core::samaveda::ChantSchool::ALL.map(|s| s.slug())),
        ),
    ] {
        if let Some(value) = input.get(field) {
            check_action_shape(value, &json!({"type":"string","enum":choices}), field)?;
        }
    }
    let mut action: StudioAction = parse(input)?;
    if let Some(ids) = &mut action.masters {
        if ids.len() > crate::MAX_ACTIVE_MASTERS {
            return Err(format!(
                "masters: kies maximaal {} meesters",
                crate::MAX_ACTIVE_MASTERS
            ));
        }
        for (index, id) in ids.iter().enumerate() {
            if crate::find_master(id).is_none() {
                return Err(format!("masters[{index}]: onbekende meester {id:?}"));
            }
        }
        *ids = crate::normalize_masters(ids);
    }
    if let Some(sound) = action.sound.as_mut() {
        let field = if input.get("klank").is_some() {
            "klank"
        } else {
            "sound"
        };
        validate_cockpit(sound, field)?;
        // Accept the dashed Soul spelling in actions and send hosts the stable slug.
        if let Some(soul) = &mut sound.soul {
            *soul = soul.replace('-', "_");
        }
    }
    let summary = validate_studio_action(&action)?;
    Ok((action, summary))
}

// Check the new nested controls against the tool's own field definitions, keeping
// the full path that serde_json alone drops when deserializing from a Value.
fn check_action_shape(value: &Value, schema: &Value, path: &str) -> Result<()> {
    let kind = schema["type"].as_str().expect("action schema type");
    let matches = match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        _ => unreachable!("action schema type {kind}"),
    };
    if !matches {
        return Err(format!("{path}: expected {kind}"));
    }
    if let Some(items) = value.as_array() {
        for (index, item) in items.iter().enumerate() {
            check_action_shape(item, &schema["items"], &format!("{path}[{index}]"))?;
        }
    }
    if let Some(object) = value.as_object() {
        let properties = &schema["properties"];
        if let Some(required) = schema["required"].as_array() {
            for name in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(name) {
                    return Err(format!("{path}.{name}: required field is missing"));
                }
            }
        }
        for (name, field) in object {
            let key = if name == "antwoord" && properties.get("reply").is_some() {
                if object.contains_key("reply") {
                    return Err(format!("{path}.reply: use reply or antwoord once"));
                }
                "reply"
            } else {
                name
            };
            let spec = properties
                .get(key)
                .ok_or_else(|| format!("{path}.{name}: unknown field"))?;
            check_action_shape(field, spec, &format!("{path}.{name}"))?;
        }
    }
    if let Some(number) = value.as_f64()
        && let (Some(min), Some(max)) = (schema["minimum"].as_f64(), schema["maximum"].as_f64())
        && !(min..=max).contains(&number)
    {
        return Err(format!("{path}: expected a number in {min}..={max}"));
    }
    if let Some(choices) = schema["enum"].as_array() {
        let dashed_soul = path.ends_with(".soul")
            && value
                .as_str()
                .is_some_and(|slug| choices.contains(&Value::String(slug.replace('-', "_"))));
        if !choices.contains(value) && !dashed_soul {
            let allowed = choices
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("{path}: choose one of {allowed}"));
        }
    }
    Ok(())
}

fn validate_cockpit(sound: &CockpitAction, path: &str) -> Result<()> {
    if *sound == CockpitAction::default() {
        return Err(format!(
            "{path}: provide at least one cockpit control or reply"
        ));
    }
    if let Some(key) = &sound.key {
        let mut words = key.split_whitespace();
        let valid_tonic = words.next().is_some_and(|note| {
            matches!(note.as_bytes(), [b'A'..=b'G'] | [b'A'..=b'G', b'#' | b'b'])
        });
        let mode = words.next().map(str::to_ascii_lowercase);
        if !valid_tonic
            || !matches!(
                mode.as_deref(),
                None | Some("major" | "minor" | "aeolian" | "dorian" | "phrygian" | "mixolydian")
            )
            || words.next().is_some()
        {
            return Err(format!(
                "{path}.key: expected a musical key such as D minor"
            ));
        }
    }
    if let Some(reply) = &sound.reply
        && (reply.trim().is_empty() || reply.contains('\u{2014}'))
    {
        return Err(format!("{path}.reply: use nonempty text without em dashes"));
    }
    Ok(())
}

fn validate_studio_action(action: &StudioAction) -> Result<String> {
    let mut parts = Vec::new();
    if let Some(orbit) = action.orbit_rhythm {
        orbit.validate()?;
        parts.push(format!("Tijdskristal · {}", orbit.ratio.label_nl()));
    }
    if let Some(space) = &action.space {
        space.validate()?;
        parts.push(format!("space={}", space.track));
    }
    if let Some(mode) = action.listen_mode {
        parts.push(format!("listen_mode={}", mode.slug()));
    }
    if let Some(school) = action.chant_school {
        parts.push(format!("chant_school={}", school.slug()));
    }
    if let Some(op) = action.samavikara {
        parts.push(format!("samavikara={}", op.slug()));
    }
    if let Some(masters) = &action.masters {
        parts.push(format!("masters=[{}]", masters.join(",")));
    }
    for (field, value, choices) in [
        (
            "set_tuning",
            action.set_tuning.as_deref(),
            TUNING_SLUGS.as_slice(),
        ),
        (
            "set_raga",
            action.set_raga.as_deref(),
            RAGA_SLUGS.as_slice(),
        ),
        (
            "arrange_shape",
            action.arrange_shape.as_deref(),
            ARRANGE_SHAPES.as_slice(),
        ),
        (
            "room_band",
            action.room_band.as_deref(),
            ROOM_BAND_FEELS.as_slice(),
        ),
        (
            "finish_mix",
            action.finish_mix.as_deref(),
            FINISH_STYLES.as_slice(),
        ),
    ] {
        if let Some(value) = value {
            if !choices.contains(&value) {
                return Err(format!("{field}: choose one of {}", choices.join(", ")));
            }
            parts.push(format!("{field}={value}"));
        }
    }
    if let Some(value) = action.set_ascent {
        if !(0.0..=1.0).contains(&value) {
            return Err("set_ascent: expected a number in 0..1".into());
        }
        parts.push(format!("set_ascent={value}"));
    }
    for (field, value) in [
        ("set_tanpura", action.set_tanpura),
        ("apply_sadhana_arc", action.apply_sadhana_arc),
        ("mix_breath", action.mix_breath),
    ] {
        if let Some(value) = value {
            parts.push(format!("{field}={value}"));
        }
    }
    if let Some(plan) = &action.plan {
        plan.validate()?;
        parts.push("plan".into());
    }
    if let Some(module) = &action.module {
        module.validate(action.plan.as_ref())?;
        parts.push("module".into());
    }
    if action.sound.is_some() {
        parts.push("sound".into());
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command};

    #[test]
    fn control_studio_validates_arrange_shape_and_finish_mix() {
        let schemas = definitions();
        let schema = schemas
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "control_studio")
            .unwrap();
        let properties = &schema["input_schema"]["properties"];
        for (field, choices, alias) in [
            (
                "arrange_shape",
                &["rustige_reis", "band", "spiraal", "samaveda"][..],
                "podium",
            ),
            (
                "finish_mix",
                &["streaming", "club", "vinyl", "cinema"][..],
                "warm",
            ),
        ] {
            assert_eq!(properties[field]["enum"], json!(choices));
            for choice in choices {
                let input = json!({ (field): choice });
                let (action, summary) = studio_action(&input).unwrap();
                assert_eq!(
                    StudioAction::parse_json(&input.to_string()).unwrap(),
                    action
                );
                assert_eq!(summary, format!("{field}={choice}"));
            }
            for invalid in [json!(alias), json!(""), json!(null), json!(42)] {
                let input = json!({ (field): invalid });
                assert!(studio_action(&input).unwrap_err().starts_with(field));
            }
        }
    }

    #[test]
    fn chant_actions_and_schema_share_the_core_enums() {
        use nada_core::samaveda::{ChantSchool, SamavikaraOp};
        for op in SamavikaraOp::ALL {
            for school in ChantSchool::ALL {
                let input = json!({"samavikara":op.slug(), "chant_school":school.slug(), "select_track":"stem"});
                let (action, _) = studio_action(&input).unwrap();
                assert_eq!(action.samavikara, Some(op));
                assert_eq!(action.chant_school, Some(school));
                assert_eq!(
                    StudioAction::parse_json(&input.to_string()).unwrap(),
                    action
                );
            }
        }
        for field in ["samavikara", "chant_school"] {
            for bad in [json!("onbekend"), json!(null), json!(7)] {
                assert!(
                    studio_action(&json!({(field):bad}))
                        .unwrap_err()
                        .starts_with(field)
                );
            }
        }
    }

    #[test]
    fn control_studio_accepts_the_five_kamerband_rooms() {
        let schemas = definitions();
        let schema = schemas
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "control_studio")
            .unwrap();
        let rooms = &schema["input_schema"]["properties"]["room_band"];
        assert_eq!(
            rooms["enum"],
            json!(["hout", "zaal", "mist", "gramageya", "aranyageya"])
        );
        for feel in ["hout", "zaal", "mist", "gramageya", "aranyageya"] {
            let input = json!({"room_band": feel});
            let (action, summary) = studio_action(&input).unwrap();
            assert_eq!(action.room_band.as_deref(), Some(feel));
            assert_eq!(
                StudioAction::parse_json(&input.to_string()).unwrap(),
                action
            );
            assert_eq!(summary, format!("room_band={feel}"));
        }
        for invalid in [json!("kapel"), json!(""), json!(null), json!(42)] {
            assert!(
                studio_action(&json!({"room_band": invalid}))
                    .unwrap_err()
                    .starts_with("room_band")
            );
        }
    }

    #[test]
    fn control_studio_validates_and_queues_mix_breath() {
        let schemas = definitions();
        let schema = schemas
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "control_studio")
            .unwrap();
        assert_eq!(
            schema["input_schema"]["properties"]["mix_breath"]["type"],
            "boolean"
        );
        let temp = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-agent-balance",
        )
        .unwrap();
        nada_core::new_project(&temp).unwrap();
        let mut draft = Draft::open(&temp).unwrap();
        let original = draft.text.clone();
        let mut actions = Vec::new();
        let result = execute(
            &mut draft,
            &mut actions,
            None,
            "control_studio",
            &json!({"mix_breath": true}),
            &|_| panic!("no generator"),
        );
        fs::remove_dir_all(&temp).unwrap();
        assert!(result.unwrap().0.contains("mix_breath=true"));
        assert_eq!(actions[0].mix_breath, Some(true));
        assert_eq!(
            actions,
            [StudioAction::parse_json(r#"{"mix_breath":true}"#).unwrap()]
        );
        assert_eq!(draft.text, original);
        for invalid in [json!("true"), Value::Null] {
            assert!(
                studio_action(&json!({"mix_breath": invalid}))
                    .unwrap_err()
                    .contains("mix_breath")
            );
        }
    }

    #[test]
    fn library_tools_own_wav_and_nam_until_preview_is_kept_or_discarded() {
        const CHILD: &str = "NADA_AGENT_LIBRARY_CHILD_DIR";
        if let Some(temp) = std::env::var_os(CHILD) {
            exercise_library_tools(Path::new(&temp));
            return;
        }
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let temp =
            nada_core::export::create_exclusive_staging_dir(&parent, "nada-agent-library").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tools::tests::library_tools_own_wav_and_nam_until_preview_is_kept_or_discarded",
                "--nocapture",
            ])
            .env(CHILD, &temp)
            .env("NADA_LIBRARY_DIR", temp.join("library"))
            .output();
        let _ = fs::remove_dir_all(&temp);
        let output = output.unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }

    fn exercise_library_tools(temp: &Path) {
        let source = temp.join("source");
        fs::create_dir_all(source.join("rigs")).unwrap();
        fs::write(
            source.join("rigs/drive.nam"),
            r#"{
            "version":"0.5.4","architecture":"LSTM","sample_rate":44100,
            "config":{"num_layers":2,"input_size":1,"hidden_size":1},
            "weights":[0.7,-0.1,0.2,0.3,1.1,0.4,-0.6,0.2,0.1,-0.15,0.05,0.3,0.2,-0.3,
                       0.3,0.2,-0.1,0.25,1.2,-0.2,0.4,0.3,0.1,0.2,-0.05,-0.3,-0.2,0.35,1.7,-0.06]
        }"#,
        )
        .unwrap();
        let wave: Vec<_> = (0..512)
            .map(|i| [((i % 80) as f32 - 40.0) * 0.01; 2])
            .collect();
        nada_gen::Audio::from_stereo(wave)
            .unwrap()
            .save_wav(source.join("voice.wav"))
            .unwrap();
        let text = r#"order = ["bas"]
            key = "D minor"
            [sounds.voice]
            file = "voice.wav"
            [tracks.bas]
            instrument = { kind = "sampler", sound = "voice" }
            [[tracks.bas.fx]]
            name = "drive"
            kind = "neural_amp"
            model_a = "rigs/drive.nam"
            [[tracks.bas.clips]]
            kind = "notes"
            start_beats = 0.0
            length_beats = 1.0
            notes = "0 38 0.75 0.7"
        "#;
        nada_core::new_project_from_text(&source, text).unwrap();

        let dispatch = |draft: &mut Draft<'_>, name, args: Value| {
            let schemas = definitions();
            assert!(
                schemas
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tool| tool["name"] == name)
            );
            execute(draft, &mut Vec::new(), None, name, &args, &|_| {
                panic!("no generator")
            })
            .map(|(value, _)| serde_json::from_str::<Value>(&value).unwrap())
        };
        let mut draft = Draft::open(&source).unwrap();
        let saved = dispatch(
            &mut draft,
            "save_to_library",
            json!({
                "name":"Nachtkwik","track":"bas","origin":"kweek","detail":"Tegenspel",
                "tags":["bas","stem"],"favorite":true,"notes":"Een droge stem onder de bas"
            }),
        )
        .unwrap();
        assert_eq!(saved["id"], "n-nachtkwik");
        let matches = dispatch(
            &mut draft,
            "browse_library",
            json!({
                "origin":"kweek","query":"nacht","favorite":true,"tags":["stem"]
            }),
        )
        .unwrap();
        assert_eq!(matches["entries"][0]["id"], saved["id"]);
        assert_eq!(
            matches["entries"][0]["notes"],
            "Een droge stem onder de bas"
        );
        let sample = dispatch(
            &mut draft,
            "save_to_library",
            json!({"name":"Stem","sample":"voice"}),
        )
        .unwrap();
        assert_eq!(sample["kind"], "sample");
        assert!(!draft.turn_changed());

        let target = temp.join("target");
        let original = "# Persoonlijke notitie\norder = []\n";
        nada_core::new_project_from_text(&target, original).unwrap();
        let mut draft = Draft::open(&target).unwrap();
        let bad = dispatch(
            &mut draft,
            "load_from_library",
            json!({"id":saved["id"],"mode":"replace_sound"}),
        );
        assert!(bad.is_err());
        let load = |draft: &mut Draft<'_>| {
            dispatch(
                draft,
                "load_from_library",
                json!({
                    "id":saved["id"],"mode":"add_tracks"
                }),
            )
            .unwrap()
        };
        let loaded = load(&mut draft);
        assert_eq!(loaded["primary_track"], "bas");
        assert_eq!(loaded["added_tracks"], json!(["bas"]));
        let pending = draft.pending();
        assert_eq!(pending.generated_files.len(), 2);
        for extension in ["wav", "nam"] {
            assert!(
                pending
                    .generated_files
                    .iter()
                    .any(|file| file.extension().is_some_and(|ext| ext == extension)
                        && file.is_file())
            );
        }
        assert!(pending.proposed_text.starts_with("# Persoonlijke notitie"));
        assert_eq!(
            fs::read_to_string(target.join(nada_core::PROJECT_FILE)).unwrap(),
            original
        );
        nada_core::Session::from_text(&target, &pending.proposed_text).unwrap();
        pending.discard();
        assert!(pending.generated_files.iter().all(|file| !file.exists()));

        let mut draft = Draft::open(&target).unwrap();
        load(&mut draft);
        let mut pending = draft.pending();
        let moved_to = temp.join("another-project");
        fs::create_dir_all(moved_to.join("rigs")).unwrap();
        let rig = pending
            .generated_files
            .iter()
            .find(|file| file.extension().is_some_and(|ext| ext == "nam"))
            .unwrap();
        let occupied = moved_to.join("rigs").join(rig.file_name().unwrap());
        fs::write(&occupied, b"existing rig").unwrap();
        nada_core::new_project_from_text(&moved_to, original).unwrap();
        pending.rebase_onto_loaded_doc(&moved_to, original).unwrap();
        assert!(draft.generated.iter().all(|file| !file.exists()));
        assert_eq!(fs::read(&occupied).unwrap(), b"existing rig");
        nada_core::Session::from_text(&moved_to, &pending.proposed_text).unwrap();
        assert_eq!(pending.generated_files.len(), 2);
        pending.discard();
        assert!(pending.generated_files.iter().all(|file| !file.exists()));
        assert!(occupied.is_file());

        let mut draft = Draft::open(&target).unwrap();
        load(&mut draft);
        let pending = draft.pending();
        assert!(pending.commit().unwrap());
        pending.discard();
        assert!(pending.generated_files.iter().all(|file| file.is_file()));
        assert_eq!(
            nada_core::Session::open(&target).unwrap().project.order,
            ["bas"]
        );
    }
}
