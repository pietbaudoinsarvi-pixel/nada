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

pub type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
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

    fn run(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        mut emit: impl FnMut(Event),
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
                let turn = api.turn(&system, &tools, &messages, &mut usage, &mut emit)?;
                match turn.reason.as_str() {
                    "refusal" => return Err("Claude declined this request.".into()),
                    "max_tokens" => {
                        return Err("Claude ran out of output tokens before finishing.".into());
                    }
                    "tool_use" => {
                        let mut results = Vec::new();
                        for (block, error) in turn.content.iter().zip(turn.input_errors) {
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
    let mut draft = Draft::open(dir)?;
    let result: Result<_> = (|| {
        let sounds = draft.make_sound(request, nada_gen::generate)?;
        draft.commit()?;
        Ok(sounds)
    })();
    result.map_err(|error| draft.failure(error))
}

#[cfg(test)]
mod tests;
