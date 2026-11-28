//! Nada's transactional, blocking assistant. The caller owns the conversation.
mod messages;
mod project;
mod tools;

pub use nada_gen::Provider;
pub use project::{ProjectSound, SoundMode, SoundRequest};

use messages::Messages;
use nada_gen::{GeneratedSound, GenerationRequest};
use project::Draft;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Default)]
pub struct Conversation {
    messages: Vec<Value>,
}

#[derive(Clone, Debug)]
pub enum Event {
    Text(String),
    ToolStarted(String),
    ToolFinished(String),
    Final(String),
    Usage(Usage),
}

#[derive(Clone, Copy, Debug)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    /// Estimated USD at list price, or None when any model's price is unknown.
    pub cost_usd: Option<f64>,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            input_tokens: 0,
            output_tokens: 0,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
            cost_usd: Some(0.0),
        }
    }
}

pub struct Outcome {
    pub answer: String,
    pub committed: bool,
    pub usage: Usage,
}

/// Per-request controls for hosts that stream into an interactive interface.
#[derive(Clone, Default)]
pub struct AskOptions<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub cancel: Option<&'a AtomicBool>,
    /// Test-only Claude Messages endpoint. Uses a dummy credential.
    pub fake_endpoint: Option<&'a str>,
}

impl Conversation {
    /// Stream a musician's request. Keep this instance for follow-up requests.
    /// Only successful requests advance the conversation or publish the draft.
    pub fn ask(&mut self, dir: &Path, prompt: &str, emit: impl FnMut(Event)) -> Result<Outcome> {
        self.run(
            dir,
            prompt,
            &Messages::from_settings()?,
            nada_gen::generate,
            emit,
        )
    }

    pub fn ask_with(
        &mut self,
        dir: &Path,
        prompt: &str,
        options: AskOptions<'_>,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        emit: impl FnMut(Event),
    ) -> Result<Outcome> {
        let mut api = if let Some(url) = options.fake_endpoint {
            Messages::fake(url)?
        } else {
            Messages::from_settings()?
        };
        if let Some(model) = options.model {
            api.model = model.into();
        }
        if let Some(effort) = options.effort {
            api.effort = effort.into();
        }
        self.run_controlled(dir, prompt, &api, generate, emit, options.cancel)
    }

    fn run(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        emit: impl FnMut(Event),
    ) -> Result<Outcome> {
        self.run_controlled(dir, prompt, api, generate, emit, None)
    }

    fn run_controlled(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        mut emit: impl FnMut(Event),
        cancel: Option<&AtomicBool>,
    ) -> Result<Outcome> {
        let mut draft = Draft::open(dir)?;
        let system = json!([
            {"type":"text", "text":include_str!("../assistant.md")},
            {"type":"text", "text":nada_core::describe(), "cache_control":{"type":"ephemeral"}},
        ]);
        let tools = tools::definitions();
        let mut messages = self.messages.clone();
        messages.push(json!({
            "role":"user",
            "content":[
                {"type":"text","text":format!("Current project.toml:\n{}", draft.text)},
                {"type":"text","text":prompt},
            ],
        }));
        let mut usage = Usage::default();
        let response = (|| {
            loop {
                let turn = api.turn(&system, &tools, &messages, &mut usage, &mut emit, cancel)?;
                match turn.reason.as_str() {
                    "refusal" => return Err("Claude declined this request.".into()),
                    "max_tokens" => {
                        return Err("Claude ran out of output tokens before finishing.".into());
                    }
                    "tool_use" => {
                        let mut results = Vec::new();
                        for (block, error) in turn.content.iter().zip(turn.input_errors) {
                            check_cancel(cancel)?;
                            if block["type"] == "tool_use" {
                                results.push(tools::run(
                                    &mut draft,
                                    block,
                                    error.as_deref(),
                                    &generate,
                                    &mut emit,
                                )?);
                            }
                        }
                        if results.is_empty() {
                            return Err(
                                "Claude stopped for tools without supplying a tool call.".into()
                            );
                        }
                        messages.push(json!({"role":"assistant","content":turn.content}));
                        messages.push(json!({"role":"user","content":results}));
                    }
                    "end_turn" => {
                        check_cancel(cancel)?;
                        let answer = turn
                            .content
                            .iter()
                            .filter(|block| block["type"] == "text")
                            .filter_map(|block| block["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                            .replace(&api.key, "[redacted]");
                        let committed = draft.commit()?;
                        messages.push(json!({"role":"assistant","content":turn.content}));
                        self.messages = messages;
                        return Ok((answer, committed));
                    }
                    _ => return Err("Claude stopped before completing the request.".into()),
                }
            }
        })();
        match response {
            Ok((answer, committed)) => {
                emit(Event::Final(answer.clone()));
                emit(Event::Usage(usage));
                Ok(Outcome {
                    answer,
                    committed,
                    usage,
                })
            }
            Err(error) => {
                emit(Event::Usage(usage));
                Err(draft.failure(error))
            }
        }
    }
}

/// Generate and register sounds as a single, undoable project revision.
pub fn sound(dir: &Path, request: SoundRequest) -> Result<Vec<ProjectSound>> {
    sound_with(dir, request, nada_gen::generate)
}

/// Register sounds generated by the host's configured provider in one revision.
pub fn sound_with(
    dir: &Path,
    request: SoundRequest,
    generate: impl FnOnce(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
) -> Result<Vec<ProjectSound>> {
    let mut draft = Draft::open(dir)?;
    let result: Result<_> = (|| {
        let sounds = draft.make_sound(request, generate)?;
        draft.commit()?;
        Ok(sounds)
    })();
    result.map_err(|error| draft.failure(error))
}

fn check_cancel(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        Err("Stopped assistant request.".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
