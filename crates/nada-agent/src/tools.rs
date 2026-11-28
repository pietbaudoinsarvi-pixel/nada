use crate::{
    Event, Result, Update,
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
    ])
}

pub(crate) fn run(
    draft: &mut Draft<'_>,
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
        _ => "Checking a tool call".into(),
    };
    emit(Event::ToolStarted(label).into());
    let result = input_error.map_or_else(
        || execute(draft, name, input, generate),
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
        _ => Err("Unknown tool.".into()),
    }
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
