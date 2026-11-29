//! Gemini and OpenAI behind the same turn as Claude. The conversation stays in the
//! Messages format; each provider translates it on the way out and back.
use crate::messages::{Messages, Tokens, Turn, api_error, read_sse, redact};
use crate::{Event, Result, Update, Usage};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, io::BufReader, sync::atomic::AtomicBool};

/// The language model behind the assistant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AssistantProvider {
    /// `NADA_ASSISTANT_PROVIDER` if set, else the first configured key:
    /// Anthropic, Gemini, then OpenAI. AGY is the fallback when installed.
    #[default]
    Auto,
    Anthropic,
    Gemini,
    OpenAI,
    Agy,
}

impl AssistantProvider {
    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::OpenAI => "openai",
            Self::Agy => "agy",
        }
    }
}

impl std::str::FromStr for AssistantProvider {
    type Err = &'static str;

    fn from_str(name: &str) -> std::result::Result<Self, Self::Err> {
        match name.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "gemini" | "google" => Ok(Self::Gemini),
            "openai" => Ok(Self::OpenAI),
            "agy" => Ok(Self::Agy),
            _ => Err("Expected auto, anthropic, gemini, openai or agy"),
        }
    }
}

const MODELS: &[(&str, &str)] = &[
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
    ("claude-fable-5-2", "Claude Fable 5.2"),
    ("claude-opus-4-6", "Claude Opus 4.6"),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
    ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
    ("gemini-2.5-pro", "Gemini 2.5 Pro"),
    ("gemini-2.5-flash", "Gemini 2.5 Flash"),
    ("gemini-2.5-flash-lite", "Gemini 2.5 Flash-Lite"),
    ("gpt-5", "GPT-5"),
    ("gpt-5-mini", "GPT-5 mini"),
    ("gpt-4.1", "GPT-4.1"),
    ("gpt-4o", "GPT-4o"),
    ("o3", "o3"),
    (crate::agy::DEFAULT_MODEL, "Gemini 4 Neon"),
];

/// Model ids and display names for a settings menu, default model first.
/// Auto lists every provider's models.
pub fn available_models(provider: AssistantProvider) -> &'static [(&'static str, &'static str)] {
    match provider {
        AssistantProvider::Auto => MODELS,
        AssistantProvider::Anthropic => &MODELS[..7],
        AssistantProvider::Gemini => &MODELS[7..10],
        AssistantProvider::OpenAI => &MODELS[10..15],
        AssistantProvider::Agy => &MODELS[15..],
    }
}

pub(crate) fn resolve(
    provider: AssistantProvider,
    model: Option<&str>,
) -> Result<AssistantProvider> {
    if provider != AssistantProvider::Auto {
        return Ok(provider);
    }
    if let Some(named) = model.and_then(owner) {
        return Ok(named);
    }
    if let Some(setting) =
        nada_gen::setting("NADA_ASSISTANT_PROVIDER").map_err(|e| e.to_string())?
    {
        let chosen = setting
            .parse()
            .map_err(|e| format!("NADA_ASSISTANT_PROVIDER: {e}."))?;
        if chosen != AssistantProvider::Auto {
            return Ok(chosen);
        }
    }
    for candidate in [
        AssistantProvider::Anthropic,
        AssistantProvider::Gemini,
        AssistantProvider::OpenAI,
    ] {
        if nada_gen::api_key(setting_names(candidate).0)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Ok(candidate);
        }
    }
    Ok(if crate::agy::find().is_some() {
        AssistantProvider::Agy
    } else {
        AssistantProvider::Anthropic
    })
}

fn owner(model: &str) -> Option<AssistantProvider> {
    if model.starts_with("claude") {
        Some(AssistantProvider::Anthropic)
    } else if model == crate::agy::DEFAULT_MODEL {
        Some(AssistantProvider::Agy)
    } else if model.starts_with("gemini") {
        Some(AssistantProvider::Gemini)
    } else if model.starts_with("gpt")
        || (model.starts_with('o') && model[1..].starts_with(|c: char| c.is_ascii_digit()))
    {
        Some(AssistantProvider::OpenAI)
    } else {
        None
    }
}

pub(crate) fn setting_names(
    provider: AssistantProvider,
) -> (&'static str, &'static str, &'static str) {
    match provider {
        AssistantProvider::Gemini => ("GEMINI_API_KEY", "GEMINI_MODEL", "GEMINI_EFFORT"),
        AssistantProvider::OpenAI => ("OPENAI_API_KEY", "OPENAI_MODEL", "OPENAI_EFFORT"),
        _ => ("ANTHROPIC_API_KEY", "ANTHROPIC_MODEL", "ANTHROPIC_EFFORT"),
    }
}

pub(crate) fn default_model(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Gemini => "gemini-2.5-pro",
        AssistantProvider::OpenAI => "gpt-5",
        AssistantProvider::Agy => crate::agy::DEFAULT_MODEL,
        _ => crate::messages::DEFAULT_MODEL,
    }
}

/// For Gemini this is the models collection; the model and method follow it.
pub(crate) fn url(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Gemini => "https://generativelanguage.googleapis.com/v1beta/models",
        AssistantProvider::OpenAI => "https://api.openai.com/v1/chat/completions",
        _ => crate::messages::URL,
    }
}

pub(crate) fn label(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Gemini => "Gemini",
        AssistantProvider::OpenAI => "OpenAI",
        AssistantProvider::Agy => "AGY CLI (Neon)",
        _ => "Claude",
    }
}

pub(crate) fn service(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Gemini => "the Gemini API",
        AssistantProvider::OpenAI => "the OpenAI API",
        _ => "the Claude Messages API",
    }
}

pub(crate) fn key_page(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Gemini => "https://aistudio.google.com/apikey",
        AssistantProvider::OpenAI => "https://platform.openai.com/api-keys",
        _ => "https://platform.claude.com/settings/keys",
    }
}

pub(crate) fn system_text(system: &Value) -> String {
    system
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn blocks(message: &Value) -> impl Iterator<Item = &Value> {
    message["content"].as_array().into_iter().flatten()
}

fn result_text(block: &Value) -> String {
    match &block["content"] {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn finish(
    text: String,
    calls: Vec<Value>,
    errors: Vec<Option<String>>,
    reason: &str,
    key: &str,
) -> Turn {
    let mut content = Vec::new();
    let mut input_errors = Vec::new();
    if !text.is_empty() {
        content.push(json!({"type":"text","text":redact(&text, key)}));
        input_errors.push(None);
    }
    content.extend(calls);
    input_errors.extend(errors);
    Turn {
        reason: reason.into(),
        content,
        input_errors,
    }
}

// Gemini

/// Gemini takes an OpenAPI subset: no additionalProperties or default, upper-case types,
/// no empty `required` arrays, and `int64` format for integers exceeding 32-bit signed range.
fn gemini_schema(schema: &Value) -> Value {
    const KEPT: &[&str] = &[
        "type",
        "description",
        "enum",
        "items",
        "properties",
        "required",
        "minimum",
        "maximum",
        "minItems",
        "maxItems",
        "minLength",
        "maxLength",
        "nullable",
        "format",
        "pattern",
    ];
    let Some(fields) = schema.as_object() else {
        return schema.clone();
    };
    let mut out = Map::new();
    for (key, value) in fields {
        if !KEPT.contains(&key.as_str()) {
            continue;
        }
        if key == "required" && value.as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        let converted = match (key.as_str(), value) {
            ("type", Value::String(kind)) => Value::String(kind.to_ascii_uppercase()),
            ("items", item) => gemini_schema(item),
            ("properties", Value::Object(properties)) => Value::Object(
                properties
                    .iter()
                    .map(|(name, property)| (name.clone(), gemini_schema(property)))
                    .collect(),
            ),
            _ => value.clone(),
        };
        out.insert(key.clone(), converted);
    }
    if out.get("type").and_then(Value::as_str) == Some("INTEGER") && !out.contains_key("format") {
        let exceeds_i32 = out
            .get("maximum")
            .and_then(Value::as_i64)
            .is_some_and(|v| v > i64::from(i32::MAX))
            || out
                .get("maximum")
                .and_then(Value::as_u64)
                .is_some_and(|v| v > i32::MAX as u64)
            || out
                .get("minimum")
                .and_then(Value::as_i64)
                .is_some_and(|v| v < i64::from(i32::MIN));
        if exceeds_i32 {
            out.insert("format".into(), Value::String("int64".into()));
        }
    }
    Value::Object(out)
}

pub(crate) fn gemini_body(model: &str, system: &Value, tools: &Value, messages: &[Value]) -> Value {
    let names: HashMap<&str, &str> = messages
        .iter()
        .flat_map(blocks)
        .filter(|block| block["type"] == "tool_use")
        .filter_map(|block| Some((block["id"].as_str()?, block["name"].as_str()?)))
        .collect();
    let contents: Vec<Value> = messages
        .iter()
        .filter_map(|message| {
            let parts: Vec<Value> = blocks(message)
                .filter_map(|block| match block["type"].as_str()? {
                    "text" => Some(json!({"text": block["text"]})),
                    "tool_use" => {
                        let mut part =
                            json!({"functionCall":{"name":block["name"],"args":block["input"]}});
                        if let Some(signature) = block.get("thought_signature") {
                            part["thoughtSignature"] = signature.clone();
                        }
                        Some(part)
                    }
                    "tool_result" => {
                        let id = block["tool_use_id"].as_str().unwrap_or_default();
                        let field = if block["is_error"] == true {
                            "error"
                        } else {
                            "content"
                        };
                        Some(json!({"functionResponse":{
                            "name": names.get(id).copied().unwrap_or_default(),
                            "response": {field: result_text(block)},
                        }}))
                    }
                    _ => None, // Claude's thinking stays with Claude.
                })
                .collect();
            let role = if message["role"] == "assistant" {
                "model"
            } else {
                "user"
            };
            (!parts.is_empty()).then(|| json!({"role":role,"parts":parts}))
        })
        .collect();
    let declarations: Vec<Value> = tools
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| {
            let mut declaration = json!({"name":tool["name"],"description":tool["description"]});
            let schema = &tool["input_schema"];
            // Gemini rejects an object without properties.
            if schema["properties"]
                .as_object()
                .is_some_and(|p| !p.is_empty())
            {
                declaration["parameters"] = gemini_schema(schema);
            }
            declaration
        })
        .collect();
    let mut body = json!({
        "systemInstruction": {"parts":[{"text":system_text(system)}]},
        "contents": contents,
        "tools": [{"functionDeclarations": declarations}],
    });
    if model.starts_with("gemini-2.5") || model.starts_with("gemini-3") {
        body["generationConfig"] =
            json!({"maxOutputTokens":65536,"thinkingConfig":{"includeThoughts":true}});
    }
    body
}

pub(crate) fn gemini_turn(
    api: &Messages,
    system: &Value,
    tools: &Value,
    messages: &[Value],
    usage: &mut Usage,
    emit: &mut impl FnMut(Update),
    cancel: Option<&AtomicBool>,
) -> Result<Turn> {
    let body = gemini_body(&api.model, system, tools, messages).to_string();
    let url = format!("{}/{}:streamGenerateContent?alt=sse", api.url, api.model);
    let response = api.post(&url, &[("x-goog-api-key", &api.key)], &body, cancel)?;
    let key = api.key.as_str();
    let (mut text, mut calls, mut finish_reason, mut blocked) =
        (String::new(), Vec::new(), None, false);
    let (mut tokens, mut model) = (Tokens::default(), api.model.clone());
    let result = read_sse(BufReader::new(response), "Gemini", cancel, |data| {
        let chunk: Value =
            serde_json::from_str(data).map_err(|_| "Gemini sent an invalid stream event.")?;
        if chunk.get("error").is_some() {
            return Err(api_error(
                "Gemini interrupted the response",
                Some(&chunk),
                key,
            ));
        }
        blocked |= chunk["promptFeedback"]["blockReason"].is_string();
        if let Some(version) = chunk["modelVersion"].as_str() {
            model = version.into();
        }
        let meta = &chunk["usageMetadata"];
        if meta.is_object() {
            let count = |field: &str| meta[field].as_u64().unwrap_or(0);
            let cached = count("cachedContentTokenCount");
            tokens = Tokens([
                count("promptTokenCount").saturating_sub(cached),
                count("candidatesTokenCount") + count("thoughtsTokenCount"),
                0,
                cached,
            ]);
        }
        let candidate = &chunk["candidates"][0];
        for part in candidate["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(call) = part.get("functionCall") {
                let id = call["id"].as_str().map_or_else(
                    || format!("gemini_{}_{}", messages.len(), calls.len()),
                    str::to_owned,
                );
                let input = if call["args"].is_object() {
                    call["args"].clone()
                } else {
                    json!({})
                };
                let mut block =
                    json!({"type":"tool_use","id":id,"name":call["name"],"input":input});
                if let Some(signature) = part.get("thoughtSignature") {
                    block["thought_signature"] = signature.clone();
                }
                calls.push(block);
            } else if let Some(part_text) = part["text"].as_str().filter(|t| !t.is_empty()) {
                let shown = redact(part_text, key);
                if part["thought"] == true {
                    emit(Update::Thinking(shown));
                } else {
                    text.push_str(part_text);
                    emit(Event::Text(shown).into());
                }
            }
        }
        if let Some(reason) = candidate["finishReason"].as_str() {
            finish_reason = Some(reason.to_owned());
        }
        Ok(false)
    });
    usage.record(&model, tokens);
    result?;
    let reason = match finish_reason.as_deref() {
        _ if blocked => "refusal",
        Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII") => "refusal",
        Some("MAX_TOKENS") => "max_tokens",
        _ if !calls.is_empty() => "tool_use",
        Some("STOP") => "end_turn",
        Some(other) => other,
        None => return Err("Gemini's response ended before the final event.".into()),
    };
    let errors = vec![None; calls.len()];
    Ok(finish(text, calls, errors, reason, key))
}

// OpenAI

pub(crate) fn openai_body(
    model: &str,
    effort: &str,
    system: &Value,
    tools: &Value,
    messages: &[Value],
) -> Value {
    let mut wire = vec![json!({"role":"system","content":system_text(system)})];
    for message in messages {
        let texts: Vec<&str> = blocks(message)
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect();
        if message["role"] == "assistant" {
            let calls: Vec<Value> = blocks(message)
                .filter(|block| block["type"] == "tool_use")
                .map(|block| {
                    json!({"id":block["id"],"type":"function","function":{
                        "name":block["name"],"arguments":block["input"].to_string(),
                    }})
                })
                .collect();
            let mut turn = json!({"role":"assistant","content":
                if texts.is_empty() { Value::Null } else { texts.join("\n\n").into() }});
            if !calls.is_empty() {
                turn["tool_calls"] = calls.into();
            }
            wire.push(turn);
        } else {
            for result in blocks(message).filter(|block| block["type"] == "tool_result") {
                let prefix = if result["is_error"] == true {
                    "Error: "
                } else {
                    ""
                };
                wire.push(json!({"role":"tool","tool_call_id":result["tool_use_id"],
                    "content":format!("{prefix}{}", result_text(result))}));
            }
            if !texts.is_empty() {
                let parts: Vec<Value> = texts
                    .iter()
                    .map(|text| json!({"type":"text","text":text}))
                    .collect();
                wire.push(json!({"role":"user","content":parts}));
            }
        }
    }
    let tools: Vec<Value> = tools
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| json!({"type":"function","function":{
            "name":tool["name"],"description":tool["description"],"parameters":tool["input_schema"],
        }}))
        .collect();
    let mut body = json!({
        "model": model, "stream": true, "stream_options": {"include_usage": true},
        "messages": wire, "tools": tools,
    });
    if owner(model) == Some(AssistantProvider::OpenAI) && !model.starts_with("gpt-4") {
        body["reasoning_effort"] = match effort {
            "low" | "minimal" => effort,
            "high" | "xhigh" | "max" => "high",
            _ => "medium",
        }
        .into();
    }
    body
}

pub(crate) fn openai_turn(
    api: &Messages,
    system: &Value,
    tools: &Value,
    messages: &[Value],
    usage: &mut Usage,
    emit: &mut impl FnMut(Update),
    cancel: Option<&AtomicBool>,
) -> Result<Turn> {
    let body = openai_body(&api.model, &api.effort, system, tools, messages).to_string();
    let bearer = format!("Bearer {}", api.key);
    let response = api.post(&api.url, &[("authorization", &bearer)], &body, cancel)?;
    let key = api.key.as_str();
    let (mut text, mut refusal, mut finish_reason) = (String::new(), String::new(), None);
    let mut calls: Vec<[String; 3]> = Vec::new(); // id, name, arguments
    let (mut tokens, mut model) = (Tokens::default(), api.model.clone());
    let result = read_sse(BufReader::new(response), "OpenAI", cancel, |data| {
        if data == "[DONE]" {
            return Ok(true);
        }
        let chunk: Value =
            serde_json::from_str(data).map_err(|_| "OpenAI sent an invalid stream event.")?;
        if chunk.get("error").is_some() {
            return Err(api_error(
                "OpenAI interrupted the response",
                Some(&chunk),
                key,
            ));
        }
        if let Some(name) = chunk["model"].as_str() {
            model = name.into();
        }
        let counts = &chunk["usage"];
        if counts.is_object() {
            let cached = counts["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or(0);
            tokens = Tokens([
                counts["prompt_tokens"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(cached),
                counts["completion_tokens"].as_u64().unwrap_or(0),
                0,
                cached,
            ]);
        }
        let choice = &chunk["choices"][0];
        let delta = &choice["delta"];
        if let Some(part) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            text.push_str(part);
            emit(Event::Text(redact(part, key)).into());
        }
        for field in ["reasoning_content", "reasoning"] {
            if let Some(part) = delta[field].as_str().filter(|t| !t.is_empty()) {
                emit(Update::Thinking(redact(part, key)));
            }
        }
        if let Some(part) = delta["refusal"].as_str() {
            refusal.push_str(part);
        }
        for fragment in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = match fragment.get("index") {
                None | Some(Value::Null) => 0,
                Some(v) => v
                    .as_u64()
                    .filter(|&i| i <= 255)
                    .ok_or("OpenAI sent an out-of-range tool call.")?
                    as usize,
            };
            if calls.len() <= index {
                calls.resize_with(index + 1, Default::default);
            }
            let call = &mut calls[index];
            for (slot, value) in [&fragment["id"], &fragment["function"]["name"]]
                .into_iter()
                .enumerate()
            {
                if let Some(value) = value.as_str().filter(|v| !v.is_empty())
                    && call[slot] != value
                {
                    call[slot].push_str(value);
                }
            }
            if let Some(part) = fragment["function"]["arguments"].as_str() {
                call[2].push_str(part);
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            finish_reason = Some(reason.to_owned());
        }
        Ok(false)
    });
    usage.record(&model, tokens);
    let done = result?;
    if !done && finish_reason.is_none() {
        return Err("OpenAI's response ended before the final event.".into());
    }
    let (blocks, errors): (Vec<Value>, Vec<Option<String>>) = calls
        .into_iter()
        .filter(|[id, name, arguments]| !id.is_empty() || !name.is_empty() || !arguments.is_empty())
        .map(|[id, name, arguments]| {
            let parsed = if arguments.trim().is_empty() {
                Ok(json!({}))
            } else {
                serde_json::from_str::<Value>(&arguments)
            };
            match parsed {
                Ok(input) if input.is_object() => (
                    json!({"type":"tool_use","id":id,"name":name,"input":input}),
                    None,
                ),
                _ => (
                    json!({"type":"tool_use","id":id,"name":name,"input":{}}),
                    Some("Tool input must be a complete JSON object.".to_owned()),
                ),
            }
        })
        .unzip();
    let reason = match finish_reason.as_deref() {
        _ if !refusal.is_empty() => "refusal",
        Some("content_filter") => "refusal",
        Some("length") => "max_tokens",
        _ if !blocks.is_empty() => "tool_use",
        Some(other) if other != "stop" => other,
        _ => "end_turn",
    };
    Ok(finish(text, blocks, errors, reason, key))
}
