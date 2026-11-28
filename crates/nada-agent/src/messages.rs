use crate::{Event, Result, Usage, check_cancel};
use chrono::{DateTime, NaiveDateTime};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, SystemTime},
};

pub(crate) const URL: &str = "https://api.anthropic.com/v1/messages";
pub(crate) const DEFAULT_MODEL: &str = "claude-opus-5-5";
const PRICES: &[(&str, [f64; 4])] = &[(DEFAULT_MODEL, [4.0, 20.0, 5.0, 0.20])];

pub(crate) struct Messages {
    pub url: String,
    pub key: String,
    pub model: String,
    pub effort: String,
}

impl Messages {
    pub fn fake(url: &str) -> Result<Self> {
        if !url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|local| local.split_once('/'))
            .is_some_and(|(port, path)| port.parse::<u16>().is_ok() && path == "v1/messages")
        {
            return Err("The fake Claude endpoint must be on 127.0.0.1.".into());
        }
        Ok(Self {
            url: url.into(),
            key: "nada-test-key".into(),
            model: DEFAULT_MODEL.into(),
            effort: "medium".into(),
        })
    }
    pub fn from_settings() -> Result<Self> {
        let key = nada_gen::api_key("ANTHROPIC_API_KEY").map_err(|e| e.to_string())?;
        let Some(key) = key else {
            let path = nada_gen::config_path().map_or_else(
                || "Nada's config folder (keys.toml)".into(),
                |path| path.display().to_string(),
            );
            return Err(format!(
                "Missing API key. Set ANTHROPIC_API_KEY from https://platform.claude.com/settings/keys in the environment or add the same name as a TOML string in {path}"
            ));
        };
        let model = nada_gen::setting("ANTHROPIC_MODEL")
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| DEFAULT_MODEL.into());
        let effort = nada_gen::setting("ANTHROPIC_EFFORT")
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| "medium".into());
        Ok(Self {
            url: URL.into(),
            key,
            model,
            effort,
        })
    }

    pub fn turn(
        &self,
        system: &Value,
        tools: &Value,
        messages: &[Value],
        usage: &mut Usage,
        emit: &mut impl FnMut(Event),
        cancel: Option<&AtomicBool>,
    ) -> Result<Turn> {
        let body = json!({
            "model": self.model, "max_tokens": 64000, "stream": true,
            "thinking": {"type":"adaptive","display":"summarized"},
            "output_config": {"effort": self.effort},
            "fallbacks": "default",
            "system": system, "tools": tools, "messages": messages,
        })
        .to_string();
        for retry in 0..=2 {
            check_cancel(cancel)?;
            let response = minreq::post(&self.url)
                .with_header("x-api-key", &self.key)
                .with_header("anthropic-version", "2026-10-21")
                .with_header("anthropic-beta", "server-side-fallback-2026-07-01")
                .with_header("content-type", "application/json")
                .with_header("accept", "text/event-stream")
                .with_follow_redirects(false)
                .with_timeout(900)
                .with_body(body.as_bytes())
                .send_lazy()
                .map_err(|_| "Could not connect to the Claude Messages API.")?;
            match response.status_code {
                200 => {
                    let mut stream = Stream::default();
                    let result =
                        stream.read_controlled(BufReader::new(response), emit, &self.key, cancel);
                    stream.record_usage(usage);
                    return result.map(|()| stream.finish());
                }
                429 | 529 if retry < 2 => {
                    let delay = response
                        .headers
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
                        .and_then(|(_, value)| retry_after(value.trim()))
                        .unwrap_or_else(|| Duration::from_secs(1 << retry));
                    drop(response);
                    thread::sleep(delay);
                }
                401 => return Err("Claude rejected the API key.".into()),
                429 => return Err("Claude is still rate limiting requests after retries.".into()),
                529 => return Err("Claude is still overloaded after retries.".into()),
                status => {
                    let mut bytes = Vec::new();
                    let detail = response
                        .take(32 * 1024)
                        .read_to_end(&mut bytes)
                        .ok()
                        .and_then(|_| serde_json::from_slice::<Value>(&bytes).ok());
                    return Err(api_error(
                        &format!("Claude returned HTTP {status}"),
                        detail.as_ref(),
                        &self.key,
                    ));
                }
            }
        }
        unreachable!()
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

fn api_error(prefix: &str, body: Option<&Value>, key: &str) -> String {
    if let Some(message) = body.and_then(|value| value["error"]["message"].as_str()) {
        let message = message
            .replace(key, "[redacted]")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        format!("{prefix}: {}.", message.trim_end_matches('.'))
    } else {
        format!("{prefix}.")
    }
}

#[derive(Clone, Copy, Default)]
struct Tokens([u64; 4]);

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
    fn record(&mut self, model: &str, tokens: Tokens) {
        let [input, output, created, read] = tokens.0;
        self.input_tokens += input;
        self.output_tokens += output;
        self.cache_creation_input_tokens += created;
        self.cache_read_input_tokens += read;
        let price = PRICES
            .iter()
            .find(|(id, _)| *id == model)
            .map(|(_, rates)| {
                tokens
                    .0
                    .iter()
                    .zip(rates)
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
    fn read_controlled(
        &mut self,
        mut reader: impl BufRead,
        emit: &mut impl FnMut(Event),
        key: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<()> {
        let mut line = String::new();
        let mut data = String::new();
        loop {
            check_cancel(cancel)?;
            line.clear();
            let count = reader
                .read_line(&mut line)
                .map_err(|_| "The connection to Claude ended during the response.")?;
            if count == 0 {
                return Err("Claude's response ended before the final event.".into());
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if data.is_empty() {
                    continue;
                }
                let event: Value = serde_json::from_str(&data)
                    .map_err(|_| "Claude sent an invalid stream event.")?;
                if self.event(&event, emit, key)? {
                    return Ok(());
                }
                data.clear();
            } else if let Some(fragment) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(fragment.strip_prefix(' ').unwrap_or(fragment));
            }
        }
    }

    fn event(&mut self, event: &Value, emit: &mut impl FnMut(Event), key: &str) -> Result<bool> {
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
                let value = event["content_block"].clone();
                if value["type"] == "text"
                    && let Some(text) = value["text"].as_str().filter(|text| !text.is_empty())
                {
                    emit(Event::Text(text.replace(key, "[redacted]")));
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
                        if field == "text" {
                            emit(Event::Text(part.replace(key, "[redacted]")));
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

    fn finish(self) -> Turn {
        let (content, input_errors) = self
            .blocks
            .into_iter()
            .map(|block| (block.value, block.input_error))
            .unzip();
        Turn {
            reason: self.stop_reason.unwrap_or_default(),
            content,
            input_errors,
        }
    }
}
