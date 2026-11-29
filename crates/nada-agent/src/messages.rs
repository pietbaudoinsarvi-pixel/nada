use crate::providers::{self, AssistantProvider};
use crate::{Event, Result, Update, Usage, check_cancel};
use chrono::{DateTime, NaiveDateTime};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant, SystemTime},
};

const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);

pub(crate) fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_owned()
    } else {
        text.replace(key, "[redacted]")
    }
}

pub(crate) const URL: &str = "https://api.anthropic.com/v1/messages";
pub(crate) const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// List prices in USD per million tokens: input, output, cache write, cache read.
/// A model matches its own id or a dated or named variant of it; the longest id wins.
const PRICES: &[(&str, [f64; 4])] = &[
    ("claude-fable-5-2", [8.0, 40.0, 10.0, 0.20]),
    ("claude-fable-5-1", [10.0, 50.0, 12.5, 1.0]),
    ("claude-fable-5", [10.0, 50.0, 12.5, 1.0]),
    (DEFAULT_MODEL, [4.0, 20.0, 5.0, 0.20]),
    ("claude-opus-5", [5.0, 25.0, 6.25, 0.50]),
    ("claude-opus-4-8", [5.0, 25.0, 6.25, 0.50]),
    ("claude-opus-4-7", [5.0, 25.0, 6.25, 0.50]),
    ("claude-opus-4-6", [5.0, 25.0, 6.25, 0.50]),
    ("claude-sonnet-5-5", [2.0, 10.0, 2.5, 0.10]),
    ("claude-sonnet-5", [2.0, 10.0, 2.5, 0.20]),
    ("claude-sonnet-4-6", [3.0, 15.0, 3.75, 0.30]),
    ("claude-sonnet-4-5", [3.0, 15.0, 3.75, 0.30]),
    ("claude-haiku-5-5", [0.10, 0.50, 0.125, 0.01]),
    ("claude-haiku-4-5", [1.0, 5.0, 1.25, 0.10]),
    // Gemini caches implicitly: no write charge. Prices for prompts up to 200k tokens.
    ("gemini-2.5-pro", [1.25, 10.0, 0.0, 0.125]),
    ("gemini-2.5-flash", [0.30, 2.50, 0.0, 0.03]),
    ("gemini-2.5-flash-lite", [0.10, 0.40, 0.0, 0.01]),
    // OpenAI caches automatically: no write charge.
    ("gpt-5", [1.25, 10.0, 0.0, 0.125]),
    ("gpt-5-mini", [0.25, 2.0, 0.0, 0.025]),
    ("gpt-5-nano", [0.05, 0.40, 0.0, 0.005]),
    ("gpt-4.1", [2.0, 8.0, 0.0, 0.50]),
    ("gpt-4.1-mini", [0.40, 1.60, 0.0, 0.10]),
    ("gpt-4o", [2.50, 10.0, 0.0, 1.25]),
    ("gpt-4o-mini", [0.15, 0.60, 0.0, 0.075]),
    ("o3", [2.0, 8.0, 0.0, 0.50]),
    ("o4-mini", [1.10, 4.40, 0.0, 0.275]),
];

pub(crate) fn price(model: &str) -> Option<[f64; 4]> {
    PRICES
        .iter()
        .filter(|(id, _)| {
            model.strip_prefix(id).is_some_and(|rest| {
                // "claude-sonnet-4-5-20250929" is Sonnet 4.5; "claude-opus-5-5" is not Opus 5.
                let next = rest
                    .trim_start_matches(['-', '@'])
                    .split('-')
                    .next()
                    .unwrap_or("");
                rest.is_empty()
                    || (rest.starts_with(['-', '@'])
                        && !(next.len() <= 2 && next.bytes().all(|b| b.is_ascii_digit())))
            })
        })
        .max_by_key(|(id, _)| id.len())
        .map(|(_, rates)| *rates)
}

pub(crate) struct Messages {
    pub provider: AssistantProvider,
    pub url: String,
    pub key: String,
    pub model: String,
    pub effort: String,
    pub agy: Option<std::path::PathBuf>,
}

impl Messages {
    /// A local test endpoint with a dummy credential. The path must match the provider's.
    pub fn fake(url: &str, provider: AssistantProvider) -> Result<Self> {
        let provider = match provider {
            AssistantProvider::Auto => AssistantProvider::Anthropic,
            AssistantProvider::Agy => return Err("AGY uses a local executable.".into()),
            other => other,
        };
        let path = providers::url(provider)
            .splitn(4, '/')
            .nth(3)
            .unwrap_or_default();
        if !url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|local| local.split_once('/'))
            .is_some_and(|(port, rest)| port.parse::<u16>().is_ok() && rest == path)
        {
            return Err(format!(
                "The fake {} endpoint must be on 127.0.0.1.",
                providers::label(provider)
            ));
        }
        Ok(Self {
            provider,
            url: url.into(),
            key: "nada-test-key".into(),
            model: providers::default_model(provider).into(),
            effort: "medium".into(),
            agy: None,
        })
    }

    pub fn from_settings() -> Result<Self> {
        Self::configured(AssistantProvider::Auto, None)
    }

    /// Resolve the provider from settings and keys. A model id names its own provider.
    pub fn configured(provider: AssistantProvider, model: Option<&str>) -> Result<Self> {
        let provider = providers::resolve(provider, model)?;
        if provider == AssistantProvider::Agy {
            let agy = crate::agy::find().ok_or(
                "AGY CLI (Neon) needs an executable agy on PATH or in /home/piet/.local/bin.",
            )?;
            return Ok(Self {
                provider,
                url: String::new(),
                key: String::new(),
                model: model
                    .map(str::to_owned)
                    .unwrap_or_else(|| providers::default_model(provider).into()),
                effort: String::new(),
                agy: Some(agy),
            });
        }
        let (key_name, model_name, effort_name) = providers::setting_names(provider);
        let key = nada_gen::api_key(key_name).map_err(|e| e.to_string())?;
        let Some(key) = key else {
            let path = nada_gen::config_path().map_or_else(
                || "Nada's config folder (keys.toml)".into(),
                |path| path.display().to_string(),
            );
            return Err(format!(
                "Missing API key. Set {key_name} from {} in the environment or add the same name as a TOML string in {path}",
                providers::key_page(provider)
            ));
        };
        let model = nada_gen::setting(model_name)
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| providers::default_model(provider).into());
        let effort = nada_gen::setting(effort_name)
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| "medium".into());
        Ok(Self {
            provider,
            url: providers::url(provider).into(),
            key,
            model,
            effort,
            agy: None,
        })
    }

    pub fn label(&self) -> &'static str {
        providers::label(self.provider)
    }

    pub fn turn(
        &self,
        system: &Value,
        tools: &Value,
        messages: &[Value],
        usage: &mut Usage,
        emit: &mut impl FnMut(Update),
        cancel: Option<&AtomicBool>,
    ) -> Result<Turn> {
        match self.provider {
            AssistantProvider::Gemini => {
                return providers::gemini_turn(self, system, tools, messages, usage, emit, cancel);
            }
            AssistantProvider::OpenAI => {
                return providers::openai_turn(self, system, tools, messages, usage, emit, cancel);
            }
            AssistantProvider::Agy => {
                let binary = self
                    .agy
                    .as_deref()
                    .ok_or("AGY executable is unavailable.")?;
                usage.cost_usd = None;
                return crate::agy::turn(binary, &self.model, system, messages, emit, cancel);
            }
            AssistantProvider::Anthropic | AssistantProvider::Auto => {}
        }
        let mut messages = messages.to_vec();
        for block in messages
            .iter_mut()
            .filter_map(|message| message["content"].as_array_mut())
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            block.remove("thought_signature"); // Gemini's, in a conversation that switched.
        }
        // A rolling breakpoint: the previous request already cached everything up to here.
        let users: Vec<usize> = (0..messages.len())
            .filter(|&i| messages[i]["role"] == "user")
            .collect();
        if let [.., earlier, _] = users[..]
            && let Some(last) = messages[earlier]["content"]
                .as_array_mut()
                .and_then(|content| content.last_mut())
        {
            last["cache_control"] = json!({"type":"ephemeral"});
        }
        let body = json!({
            "model": self.model, "max_tokens": 64000, "stream": true,
            "thinking": {"type":"adaptive","display":"summarized"},
            "output_config": {"effort": self.effort},
            "fallbacks": "default",
            "system": system, "tools": tools, "messages": messages,
        })
        .to_string();
        let response = self.post(
            &self.url,
            &[
                ("x-api-key", &self.key),
                ("anthropic-version", "2026-10-21"),
                ("anthropic-beta", "server-side-fallback-2026-07-01"),
            ],
            &body,
            cancel,
        )?;
        let mut stream = Stream::default();
        let result = read_sse(BufReader::new(response), "Claude", cancel, |data| {
            let event: Value =
                serde_json::from_str(data).map_err(|_| "Claude sent an invalid stream event.")?;
            stream.event(&event, emit, &self.key)
        })
        .and_then(|done| {
            if done {
                Ok(())
            } else {
                Err("Claude's response ended before the final event.".into())
            }
        });
        stream.record_usage(usage);
        result.map(|()| stream.finish(&self.key))
    }

    /// POST a streaming request, retrying rate limits and server errors with the same body.
    pub fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<minreq::ResponseLazy> {
        let label = self.label();
        for retry in 0..=2 {
            check_cancel(cancel)?;
            let mut request = minreq::post(url);
            for (name, value) in headers {
                request = request.with_header(*name, *value);
            }
            let response = request
                .with_header("content-type", "application/json")
                .with_header("accept", "text/event-stream")
                .with_follow_redirects(false)
                .with_timeout(900)
                .with_body(body.as_bytes())
                .send_lazy()
                .map_err(|_| {
                    format!(
                        "Could not connect to {}.",
                        providers::service(self.provider)
                    )
                })?;
            match response.status_code {
                200 => return Ok(response),
                429 | 500 | 502 | 503 | 504 | 529 if retry < 2 => {
                    let delay = response
                        .headers
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
                        .and_then(|(_, value)| retry_after(value.trim()))
                        .unwrap_or_else(|| Duration::from_secs(1 << retry));
                    drop(response);
                    sleep_interruptible(delay.min(MAX_RETRY_AFTER), cancel)?;
                }
                401 | 403 => return Err(format!("{label} rejected the API key.")),
                429 => {
                    return Err(format!(
                        "{label} is still rate limiting requests after retries."
                    ));
                }
                529 => return Err(format!("{label} is still overloaded after retries.")),
                status @ (500 | 502 | 503 | 504) => {
                    return Err(format!(
                        "{label} still returns HTTP {status} after retries."
                    ));
                }
                status => {
                    let mut bytes = Vec::new();
                    let detail = response
                        .take(32 * 1024)
                        .read_to_end(&mut bytes)
                        .ok()
                        .and_then(|_| serde_json::from_slice::<Value>(&bytes).ok())
                        .map(|value| match value {
                            // Gemini can wrap its error in a one-element array.
                            Value::Array(mut items) if !items.is_empty() => items.swap_remove(0),
                            other => other,
                        });
                    return Err(api_error(
                        &format!("{label} returned HTTP {status}"),
                        detail.as_ref(),
                        &self.key,
                    ));
                }
            }
        }
        unreachable!()
    }
}

/// Feed each server-sent event's data to `on_data` until it returns true.
/// Returns false when the stream ends without that.
pub(crate) fn read_sse(
    mut reader: impl BufRead,
    label: &str,
    cancel: Option<&AtomicBool>,
    mut on_data: impl FnMut(&str) -> Result<bool>,
) -> Result<bool> {
    let mut line = String::new();
    let mut data = String::new();
    loop {
        check_cancel(cancel)?;
        line.clear();
        let count = reader
            .read_line(&mut line)
            .map_err(|_| format!("The connection to {label} ended during the response."))?;
        let text = line.trim_end_matches(['\r', '\n']);
        if count == 0 || text.is_empty() {
            if !data.is_empty() {
                if on_data(&data)? {
                    return Ok(true);
                }
                data.clear();
            }
            if count == 0 {
                return Ok(false);
            }
        } else if let Some(fragment) = text.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(fragment.strip_prefix(' ').unwrap_or(fragment));
        }
    }
}

fn retry_after(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let time = NaiveDateTime::parse_from_str(value, "%a, %d %b %Y %H:%M:%S GMT")
        .ok()
        .map(|time| time.and_utc())
        .or_else(|| {
            DateTime::parse_from_rfc2822(value)
                .ok()
                .map(|time| time.to_utc())
        })?;
    Some(
        SystemTime::from(time)
            .duration_since(SystemTime::now())
            .unwrap_or_default(),
    )
}

fn sleep_interruptible(duration: Duration, cancel: Option<&AtomicBool>) -> Result<()> {
    if duration.is_zero() {
        return check_cancel(cancel);
    }
    let end = Instant::now() + duration;
    loop {
        check_cancel(cancel)?;
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

pub(crate) fn api_error(prefix: &str, body: Option<&Value>, key: &str) -> String {
    let raw = body.and_then(|value| {
        value["error"]["message"]
            .as_str()
            .or_else(|| value["error"].as_str())
    });
    if let Some(message) = raw {
        let message = redact(message, key)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !message.is_empty() {
            return format!("{prefix}: {}.", message.trim_end_matches('.'));
        }
    }
    format!("{prefix}.")
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Tokens(pub [u64; 4]);

impl Tokens {
    fn update(&mut self, value: &Value) {
        for (total, field) in self.0.iter_mut().zip([
            "input_tokens",
            "output_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]) {
            if let Some(count) = value[field].as_u64() {
                *total = count;
            }
        }
    }
}

impl Usage {
    pub(crate) fn record(&mut self, model: &str, tokens: Tokens) {
        let [input, output, created, read] = tokens.0;
        self.input_tokens += input;
        self.output_tokens += output;
        self.cache_creation_input_tokens += created;
        self.cache_read_input_tokens += read;
        let price = price(model).map(|rates| {
            tokens
                .0
                .iter()
                .zip(&rates)
                .map(|(&count, rate)| count as f64 * rate / 1_000_000.0)
                .sum::<f64>()
        });
        self.cost_usd = self
            .cost_usd
            .zip(price)
            .map(|(previous, turn)| previous + turn);
    }
}

#[derive(Default)]
struct Stream {
    model: Option<String>,
    tokens: Tokens,
    iterations: Vec<Value>,
    stop_reason: Option<String>,
    blocks: Vec<Block>,
}

struct Block {
    value: Value,
    open: bool,
    partial_input: Option<String>,
    input_error: Option<String>,
}

pub(crate) struct Turn {
    pub reason: String,
    pub content: Vec<Value>,
    pub input_errors: Vec<Option<String>>,
}

impl Stream {
    fn event(&mut self, event: &Value, emit: &mut impl FnMut(Update), key: &str) -> Result<bool> {
        let malformed = "Claude sent an incomplete or out-of-order stream event.";
        let index = || {
            event["index"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or(malformed)
        };
        match event["type"].as_str().ok_or(malformed)? {
            "message_start" => {
                let msg = &event["message"];
                if self.model.is_some() {
                    return Err(malformed.into());
                }
                self.model = Some(msg["model"].as_str().ok_or(malformed)?.into());
                self.update_usage(&msg["usage"]);
            }
            "content_block_start" => {
                if index()? != self.blocks.len() || !event["content_block"].is_object() {
                    return Err(malformed.into());
                }
                let mut value = event["content_block"].clone();
                if value["type"] == "text"
                    && let Some(text) = value["text"].as_str().filter(|text| !text.is_empty())
                {
                    let shown = redact(text, key);
                    value["text"] = Value::String(shown.clone());
                    emit(Event::Text(shown).into());
                } else if value["type"] == "thinking"
                    && let Some(thought) = value["thinking"].as_str().filter(|t| !t.is_empty())
                {
                    let shown = redact(thought, key);
                    value["thinking"] = Value::String(shown.clone());
                    emit(Update::Thinking(shown));
                }
                self.blocks.push(Block {
                    value,
                    open: true,
                    partial_input: None,
                    input_error: None,
                });
            }
            "content_block_delta" => {
                let block = self
                    .blocks
                    .get_mut(index()?)
                    .filter(|block| block.open)
                    .ok_or(malformed)?;
                let delta = &event["delta"];
                match delta["type"].as_str().ok_or(malformed)? {
                    "input_json_delta" if block.value["type"] == "tool_use" => {
                        block
                            .partial_input
                            .get_or_insert_with(String::new)
                            .push_str(delta["partial_json"].as_str().ok_or(malformed)?);
                    }
                    kind => {
                        let (block_type, field) = match kind {
                            "text_delta" => ("text", "text"),
                            "thinking_delta" => ("thinking", "thinking"),
                            "signature_delta" => ("thinking", "signature"),
                            _ => return Ok(false),
                        };
                        if block.value["type"] != block_type {
                            return Err(malformed.into());
                        }
                        let part = delta[field].as_str().ok_or(malformed)?;
                        let mut joined = block.value[field].as_str().unwrap_or_default().to_owned();
                        joined.push_str(part);
                        block.value[field] = Value::String(joined);
                        let part = redact(part, key);
                        match field {
                            "text" => emit(Event::Text(part).into()),
                            "thinking" if !part.is_empty() => emit(Update::Thinking(part)),
                            _ => {}
                        }
                    }
                }
            }
            "content_block_stop" => {
                let block = self
                    .blocks
                    .get_mut(index()?)
                    .filter(|block| block.open)
                    .ok_or(malformed)?;
                block.open = false;
                if let Some(input) = block.partial_input.take().filter(|input| !input.is_empty()) {
                    match serde_json::from_str::<Value>(&input) {
                        Ok(value) if value.is_object() => block.value["input"] = value,
                        _ => {
                            // An unfinished object cannot be represented in a Messages request.
                            // Replay the block's original input and return an error for its ID.
                            block.input_error =
                                Some("Tool input must be a complete JSON object.".into());
                        }
                    }
                }
            }
            "message_delta" => {
                self.update_usage(&event["usage"]);
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.into());
                }
            }
            "message_stop" => {
                let terminal_failure =
                    matches!(self.stop_reason.as_deref(), Some("refusal" | "max_tokens"));
                if self.model.is_none()
                    || self.stop_reason.is_none()
                    || (!terminal_failure && self.blocks.iter().any(|block| block.open))
                {
                    return Err(malformed.into());
                }
                return Ok(true);
            }
            "error" => {
                return Err(api_error(
                    "Claude interrupted the response",
                    Some(event),
                    key,
                ));
            }
            "ping" => {}
            _ => {} // Anthropic can add event types over time.
        }
        Ok(false)
    }

    fn update_usage(&mut self, usage: &Value) {
        self.tokens.update(usage);
        if let Some(iterations) = usage["iterations"].as_array() {
            self.iterations.clone_from(iterations);
        }
    }

    fn record_usage(&self, usage: &mut Usage) {
        let Some(model) = self.model.as_deref() else {
            return;
        };
        if self.iterations.is_empty() {
            usage.record(model, self.tokens);
        } else {
            for iteration in &self.iterations {
                let mut tokens = Tokens::default();
                tokens.update(iteration);
                usage.record(iteration["model"].as_str().unwrap_or(model), tokens);
            }
        }
    }

    fn finish(self, key: &str) -> Turn {
        let (content, input_errors) = self
            .blocks
            .into_iter()
            .map(|mut block| {
                if !key.is_empty() {
                    if block.value["type"] == "text"
                        && let Some(text) = block.value["text"].as_str()
                    {
                        block.value["text"] = Value::String(redact(text, key));
                    } else if block.value["type"] == "thinking"
                        && let Some(thought) = block.value["thinking"].as_str()
                    {
                        block.value["thinking"] = Value::String(redact(thought, key));
                    }
                }
                (block.value, block.input_error)
            })
            .unzip();
        Turn {
            reason: self.stop_reason.unwrap_or_default(),
            content,
            input_errors,
        }
    }
}
