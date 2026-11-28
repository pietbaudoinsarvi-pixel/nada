//! Nada's transactional, blocking assistant. The caller owns the conversation.
mod diff;
mod messages;
mod project;
mod providers;
mod tools;

pub use diff::ProjectDiff;
pub use nada_gen::{Provider, generate as generate_sound};
pub use project::{PendingChange, ProjectSound, SoundMode, SoundOptions, SoundRequest};
pub use providers::{AssistantProvider, available_models};

use messages::Messages;
use nada_gen::{GeneratedSound, GenerationRequest};
use project::Draft;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub type Result<T> = std::result::Result<T, String>;

/// Tool rounds one request may take before it stops, so a loop cannot burn credits.
const MAX_TOOL_ROUNDS: usize = 20;
const SNAPSHOT: &str = "Current project.toml:\n";
const SNAPSHOT_OMITTED: &str = "[earlier project.toml snapshot omitted]";
const CHAT_FILE: &str = "chat.json";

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

/// Everything `ask_directed` streams: the familiar events plus the model's thinking.
/// `Event` itself stays closed so that hosts which match on it keep compiling.
#[derive(Clone, Debug)]
pub enum Update {
    Event(Event),
    /// Summarized reasoning from Claude, Gemini thoughts or OpenAI reasoning, as it streams.
    Thinking(String),
}

impl From<Event> for Update {
    fn from(event: Event) -> Self {
        Self::Event(event)
    }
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

#[derive(Debug)]
pub struct Outcome {
    pub answer: String,
    pub committed: bool,
    pub usage: Usage,
    /// The unkept draft, when the request asked for a preview and the draft changed.
    /// Boxed to keep `Outcome` small for hosts that send it over channels.
    pub pending: Option<Box<PendingChange>>,
}

/// Per-request controls for hosts that stream into an interactive interface.
#[derive(Clone, Default)]
pub struct AskOptions<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub cancel: Option<&'a AtomicBool>,
    /// Test-only endpoint on 127.0.0.1 for the chosen provider. Uses a dummy credential.
    pub fake_endpoint: Option<&'a str>,
}

/// How far the assistant may move away from what is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Boldness {
    Subtle,
    /// The persona's own measure; adds nothing to the request.
    #[default]
    Bold,
    Strange,
}

impl std::str::FromStr for Boldness {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "subtle" => Ok(Self::Subtle),
            "bold" => Ok(Self::Bold),
            "strange" => Ok(Self::Strange),
            _ => Err("Expected subtle, bold or strange"),
        }
    }
}

/// What the musician is looking at, so "this", "here" and "what I selected" resolve.
#[derive(Clone, Debug, Default)]
pub struct StudioContext {
    pub selected_track: Option<String>,
    pub selected_clips: Vec<String>,
    pub selected_section: Option<String>,
    /// Start and end in quarter-note beats.
    pub loop_range: Option<(f64, f64)>,
    pub playhead_beats: Option<f64>,
    pub free_mode: bool,
    pub armed_track: Option<String>,
}

/// The studio-side controls of `ask_directed`. Kept apart from `AskOptions` so that
/// hosts which build `AskOptions` field by field keep compiling.
#[derive(Clone, Debug, Default)]
pub struct Direction {
    pub provider: AssistantProvider,
    pub boldness: Boldness,
    pub studio: StudioContext,
    /// Return the finished draft as `Outcome::pending` instead of committing it.
    pub preview_only: bool,
}

impl Direction {
    /// The text that travels with the prompt, or None when there is nothing to add.
    fn brief(&self) -> Option<String> {
        let studio = &self.studio;
        let mut lines = Vec::new();
        if let Some(track) = &studio.selected_track {
            lines.push(format!("Selected track: {track}"));
        }
        if !studio.selected_clips.is_empty() {
            lines.push(format!(
                "Selected clips: {}",
                studio.selected_clips.join(", ")
            ));
        }
        if let Some(section) = &studio.selected_section {
            lines.push(format!("Selected section: {section}"));
        }
        if let Some((start, end)) = studio.loop_range {
            lines.push(format!("Loop range: beats {start} to {end}"));
        }
        if let Some(beat) = studio.playhead_beats {
            lines.push(format!("Playhead: beat {beat}"));
        }
        if studio.free_mode {
            lines.push("Free mode is on: time and pitch are continuous, off the grid.".into());
        }
        if let Some(track) = &studio.armed_track {
            lines.push(format!("Armed for recording: {track}"));
        }
        let mut text = String::new();
        if !lines.is_empty() {
            text = format!(
                "The musician is looking at this. \"This\", \"here\" and \"what I selected\" mean it.\n- {}",
                lines.join("\n- ")
            );
        }
        let boldness = match self.boldness {
            Boldness::Bold => None,
            Boldness::Subtle => Some(
                "Boldness: subtle. Stay close to what is there: small, tasteful moves that keep the piece's character.",
            ),
            Boldness::Strange => Some(
                "Boldness: strange. Go further than asked: unexpected textures, freezes, shimmer, blends, transformations, bent pitch and free time. The musician previews every change, so surprise them.",
            ),
        };
        if let Some(directive) = boldness {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(directive);
        }
        (!text.is_empty()).then_some(text)
    }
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
        mut emit: impl FnMut(Event),
    ) -> Result<Outcome> {
        self.ask_directed(
            dir,
            prompt,
            options,
            &Direction::default(),
            generate,
            |update| {
                if let Update::Event(event) = update {
                    emit(event);
                }
            },
        )
    }

    /// `ask_with` plus provider choice, studio context, boldness, previews and thinking.
    pub fn ask_directed(
        &mut self,
        dir: &Path,
        prompt: &str,
        options: AskOptions<'_>,
        direction: &Direction,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        emit: impl FnMut(Update),
    ) -> Result<Outcome> {
        let mut api = if let Some(url) = options.fake_endpoint {
            let provider = match direction.provider {
                AssistantProvider::Auto => options
                    .model
                    .map_or(Ok(AssistantProvider::Anthropic), |model| {
                        providers::resolve(AssistantProvider::Auto, Some(model))
                    })?,
                chosen => chosen,
            };
            Messages::fake(url, provider)?
        } else {
            Messages::configured(direction.provider, options.model)?
        };
        if let Some(model) = options.model {
            api.model = model.into();
        }
        if let Some(effort) = options.effort {
            api.effort = effort.into();
        }
        self.run_controlled(dir, prompt, &api, direction, generate, emit, options.cancel)
    }

    /// Store the history in `<dir>/.nada/chat.json`, without snapshots or thinking.
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut messages = self.messages.clone();
        condense(&mut messages);
        let folder = dir.join(".nada");
        fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let text = serde_json::to_string_pretty(&messages).map_err(|e| e.to_string())?;
        let temporary = folder.join(format!("{CHAT_FILE}.tmp-{}", std::process::id()));
        if let Err(e) = fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, folder.join(CHAT_FILE)))
        {
            let _ = fs::remove_file(&temporary);
            return Err(format!("Could not save the chat ({e})."));
        }
        Ok(())
    }

    /// The chat saved for this project, or an empty one when there is none.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(".nada").join(CHAT_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let messages: Vec<Value> = serde_json::from_str(&text)
            .map_err(|e| format!("{} is not a saved chat ({e}).", path.display()))?;
        if !messages.iter().all(|message| {
            matches!(message["role"].as_str(), Some("user" | "assistant"))
                && message["content"].is_array()
        }) {
            return Err(format!("{} is not a saved chat.", path.display()));
        }
        Ok(Self { messages })
    }

    fn run(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        mut emit: impl FnMut(Event),
    ) -> Result<Outcome> {
        let direction = Direction::default();
        self.run_controlled(
            dir,
            prompt,
            api,
            &direction,
            generate,
            |update| {
                if let Update::Event(event) = update {
                    emit(event);
                }
            },
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_controlled(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        direction: &Direction,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        mut emit: impl FnMut(Update),
        cancel: Option<&AtomicBool>,
    ) -> Result<Outcome> {
        let mut draft = Draft::open(dir)?;
        let label = api.label();
        let mut reference = nada_core::describe();
        if !api.url.starts_with("http://127.0.0.1:")
            && let Some(rigs) = installed_nam_rigs_note(dir)
        {
            reference.push_str(&rigs);
        }
        let system = json!([
            {"type":"text", "text":include_str!("../assistant.md")},
            {"type":"text", "text":reference, "cache_control":{"type":"ephemeral"}},
        ]);
        let tools = tools::definitions();
        let mut messages = self.messages.clone();
        condense(&mut messages);
        let mut content = vec![json!({"type":"text","text":format!("{SNAPSHOT}{}", draft.text)})];
        if let Some(brief) = direction.brief() {
            content.push(json!({"type":"text","text":brief}));
        }
        content.push(json!({"type":"text","text":prompt}));
        messages.push(json!({"role":"user","content":content}));
        let mut usage = Usage::default();
        let mut rounds = 0;
        let response = (|| {
            loop {
                let turn = api.turn(&system, &tools, &messages, &mut usage, &mut emit, cancel)?;
                match turn.reason.as_str() {
                    "refusal" => return Err(format!("{label} declined this request.")),
                    "max_tokens" => {
                        return Err(format!(
                            "{label} ran out of output tokens before finishing."
                        ));
                    }
                    "tool_use" => {
                        rounds += 1;
                        if rounds > MAX_TOOL_ROUNDS {
                            return Err(format!(
                                "{label} wanted more than {MAX_TOOL_ROUNDS} rounds of tools; stopped so it would not keep spending credits."
                            ));
                        }
                        let mut results = Vec::new();
                        for (block, error) in turn.content.iter().zip(turn.input_errors) {
                            check_cancel(cancel)?;
                            if block["type"] == "tool_use" {
                                results.push(tools::run(
                                    &mut draft,
                                    block,
                                    error.as_deref(),
                                    label,
                                    &api.key,
                                    &generate,
                                    &mut emit,
                                )?);
                            }
                        }
                        if results.is_empty() {
                            return Err(format!(
                                "{label} stopped for tools without supplying a tool call."
                            ));
                        }
                        messages.push(json!({"role":"assistant","content":turn.content}));
                        messages.push(json!({"role":"user","content":results}));
                    }
                    "end_turn" => {
                        check_cancel(cancel)?;
                        let answer = messages::redact(
                            &turn
                                .content
                                .iter()
                                .filter(|block| block["type"] == "text")
                                .filter_map(|block| block["text"].as_str())
                                .collect::<Vec<_>>()
                                .join("\n"),
                            &api.key,
                        );
                        let (committed, pending) = if direction.preview_only && draft.changed() {
                            (false, Some(Box::new(draft.pending())))
                        } else {
                            (draft.commit()?, None)
                        };
                        messages.push(json!({"role":"assistant","content":turn.content}));
                        self.messages = messages;
                        return Ok((answer, committed, pending));
                    }
                    _ => return Err(format!("{label} stopped before completing the request.")),
                }
            }
        })();
        match response {
            Ok((answer, committed, pending)) => {
                emit(Event::Final(answer.clone()).into());
                emit(Event::Usage(usage).into());
                Ok(Outcome {
                    answer,
                    committed,
                    usage,
                    pending,
                })
            }
            Err(error) => {
                emit(Event::Usage(usage).into());
                Err(messages::redact(&draft.failure(error), &api.key))
            }
        }
    }
}

/// Earlier turns keep their words but not their project snapshots, so each request
/// carries one copy of the project. Changing an earlier turn invalidates the thinking
/// that followed it, so thinking from earlier turns goes too.
fn condense(messages: &mut [Value]) {
    for message in messages.iter_mut() {
        let assistant = message["role"] == "assistant";
        let Some(content) = message["content"].as_array_mut() else {
            continue;
        };
        content.retain(|block| {
            !matches!(
                block["type"].as_str(),
                Some("thinking" | "redacted_thinking")
            )
        });
        for block in content.iter_mut() {
            if block["type"] == "text"
                && block["text"]
                    .as_str()
                    .is_some_and(|text| text.starts_with(SNAPSHOT))
            {
                block["text"] = SNAPSHOT_OMITTED.into();
            }
        }
        if assistant && content.is_empty() {
            content.push(json!({"type":"text","text":"(no reply)"}));
        }
    }
}

/// Generate and register sounds as a single, undoable project revision.
pub fn sound(dir: &Path, request: SoundRequest) -> Result<Vec<ProjectSound>> {
    sound_with(dir, request, nada_gen::generate)
}

/// Generate and register sounds with additional fitting and provider controls.
pub fn sound_with_options(
    dir: &Path,
    request: SoundRequest,
    options: SoundOptions,
) -> Result<Vec<ProjectSound>> {
    register_sounds(dir, request, options, nada_gen::generate)
}

/// Register sounds generated by the host's configured provider in one revision.
pub fn sound_with(
    dir: &Path,
    request: SoundRequest,
    generate: impl FnOnce(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
) -> Result<Vec<ProjectSound>> {
    register_sounds(dir, request, SoundOptions::default(), generate)
}

fn register_sounds(
    dir: &Path,
    request: SoundRequest,
    options: SoundOptions,
    generate: impl FnOnce(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
) -> Result<Vec<ProjectSound>> {
    let mut draft = Draft::open(dir)?;
    let result: Result<_> = (|| {
        let sounds = draft.make_sound(request, options, generate)?;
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

fn installed_nam_rigs_note(dir: &Path) -> Option<String> {
    use nada_core::devices::neural_amp::{RigEntry, discover_rigs};
    let mut names: Vec<String> = discover_rigs(Some(dir))
        .into_iter()
        .filter_map(|entry| match entry {
            RigEntry::File(path) => path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned),
            RigEntry::BuiltIn(_) => None,
        })
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "\n\nINSTALLED .NAM RIGS ON THIS MACHINE (usable as neural_amp model_a / model_b)\n{}\n",
        names
            .iter()
            .map(|n| format!("  - {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

#[cfg(test)]
mod tests;
