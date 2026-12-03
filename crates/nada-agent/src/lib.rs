#![recursion_limit = "256"]
//! Nada's transactional, blocking assistant. The caller owns the conversation.
mod agy;
mod diff;
pub mod masters;
mod messages;
mod project;
mod providers;
mod reply;
mod space;
mod tools;
pub use space::SpaceAction;

pub use agy::{agy_is_warm, agy_is_warming, reset_agy, warm_agy};
pub use diff::{ProjectDiff, merge as merge_project_text};
pub use masters::{
    MASTERS, MAX_ACTIVE_MASTERS, MasterProfile, compose_master_prompt, find_master,
    normalize_masters,
};
pub use nada_gen::{Provider as SoundProvider, generate as generate_sound};
pub use project::{
    PendingChange, ProjectSound, SoundMode, SoundOptions, SoundRequest, drape_songkit_text,
};
pub use providers::resolve as resolve_provider;
pub use providers::{AssistantProvider, AssistantProvider as Provider, available_models};
pub use reply::{
    ChatOption, CockpitAction, GuideModule, ParsedReply, ProposedAction, parse_reply_tags,
};

use messages::Messages;
use nada_core::{GuidePlan, Project};
use nada_gen::{GeneratedSound, GenerationRequest};
use project::{Draft, SoundSourceSelection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub type Result<T> = std::result::Result<T, String>;

/// Tool rounds one request may take before it stops, so a loop cannot burn credits.
const MAX_TOOL_ROUNDS: usize = 20;
const SNAPSHOT: &str = "Current project.toml:\n";
const SNAPSHOT_OMITTED: &str = "[earlier project.toml snapshot omitted]";
const CONTEXT: &str = "The musician is looking at this.";
const CHAT_FILE: &str = "chat.json";

#[derive(Clone)]
pub struct Conversation {
    messages: Vec<Value>,
    session_id: u64,
}

impl Default for Conversation {
    fn default() -> Self {
        static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);
        Self {
            messages: Vec::new(),
            session_id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Text(String),
    ToolStarted(String),
    ToolFinished(String),
    Final(String),
    Usage(Usage),
}

/// Progress, reasoning and in-flight project snapshots from `ask_directed`.
/// `Event` itself stays closed so that hosts which match on it keep compiling.
#[derive(Clone, Debug)]
pub enum Update {
    Event(Event),
    /// Summarized reasoning from Claude, Gemini thoughts or OpenAI reasoning, as it streams.
    Thinking(String),
    /// A validated intermediate project, emitted after a tool changes the draft.
    LiveDraft {
        proposed_text: String,
        summary: String,
    },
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

/// A live DAW interface, transport, mode, workflow, mastering, or export action requested by the
/// assistant via the `control_studio` tool. Executed by the host app right alongside any project
/// edit and conversational reply.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioAction {
    /// Replace the piece's Guide plan as a whole.
    pub plan: Option<GuidePlan>,
    /// Offer one interactive Guide workform.
    pub module: Option<GuideModule>,
    /// Audition or set cockpit controls and optionally send the musician's answer.
    #[serde(alias = "klank")]
    pub sound: Option<CockpitAction>,
    /// Switch between `"guide"`, `"studio"` and `"kweek"`.
    pub mode: Option<String>,
    /// Switch the Studio main view: `"arrangement"`, `"field"`, or `"mixer"`.
    pub view: Option<String>,
    /// Switch the Studio bottom editor tab or open Agent Nada with `"conversation"`.
    pub editor: Option<String>,
    /// Select a track by name (or `"master"`, or `"return:<name>"`).
    pub select_track: Option<String>,
    /// Focus a step or tool in Guide mode (`"spark"`, `"arrangement"`, `"voice"`, `"field"`,
    /// `"master"`, `"warp"`, `"cadence"`, `"next"`, `"prev"`, `"blueprint"`, or any effect/instrument).
    pub guide_focus: Option<String>,
    /// Set Guide mentor level: `"verkenner"`, `"bouwer"`, or `"alchemist"`.
    pub mentor_level: Option<String>,
    /// Enter or leave full-screen Stillness listening mode.
    pub stillness: Option<bool>,
    /// Show or hide the Sounds library drawer in Studio mode.
    pub sounds_panel: Option<bool>,
    /// Show or hide the Structure ↔ Chaos Tide curve on the timeline.
    pub show_tide: Option<bool>,
    /// Show or hide Klankbeeld charts above the active workspace.
    pub show_visuals: Option<bool>,
    /// Playback transport command: `"play"`, `"stop"`, or `"toggle"`.
    pub transport: Option<String>,
    /// Move the playhead to an absolute quarter-note beat position.
    pub seek_beat: Option<f64>,
    /// Enable or disable loop playback.
    pub loop_enabled: Option<bool>,
    /// Loop start beat (quarter notes).
    pub loop_start_beat: Option<f64>,
    /// Loop end beat (quarter notes).
    pub loop_end_beat: Option<f64>,
    /// Change assistant boldness: `"subtle"`, `"bold"`, or `"strange"`.
    pub boldness: Option<String>,
    /// Replace the active Master Lenses. An empty list clears the selection.
    #[serde(default)]
    pub masters: Option<Vec<String>>,
    /// Launch AI Master analysis & preview: `"streaming"`, `"club"`, `"vinyl"`, or `"cinema"`.
    pub ai_master: Option<String>,
    /// Open export dialog (`"dialog"`) or run immediate export (`"wav_32"`, `"wav_24"`, `"wav_16"`, `"mp3"`, `"stems"`).
    pub export: Option<String>,
    /// Export range when exporting audio: `"full"` or `"loop"`.
    pub export_range: Option<String>,
    /// Optional export filename or path override (relative to project folder or absolute).
    pub export_path: Option<String>,
    /// Build a complete 48-bar multi-section arc with living volume + filter automation.
    pub whole_song_arc: Option<bool>,
    #[serde(default)]
    pub set_tuning: Option<String>,
    #[serde(default)]
    pub set_ascent: Option<f64>,
    #[serde(default)]
    pub set_raga: Option<String>,
    #[serde(default)]
    pub set_tanpura: Option<bool>,
    #[serde(default)]
    pub apply_sadhana_arc: Option<bool>,
    /// Analyze the piece and propose a psychoacoustic mix balance.
    #[serde(default)]
    pub mix_breath: Option<bool>,
    pub orbit_rhythm: Option<nada_core::orbit_rhythm::OrbitSettings>,
    pub samavikara: Option<nada_core::samaveda::SamavikaraOp>,
    pub chant_school: Option<nada_core::samaveda::ChantSchool>,
    pub space: Option<SpaceAction>,
    pub listen_mode: Option<nada_core::project::ListenMode>,
    /// Place the band in one shared room: `"hout"`, `"zaal"`, or `"mist"`.
    #[serde(default)]
    pub room_band: Option<String>,
    /// Turn the sketch into a whole piece: `"rustige_reis"`, `"band"`, or `"spiraal"`.
    #[serde(default)]
    pub arrange_shape: Option<String>,
    /// Balance and master together: `"streaming"`, `"club"`, `"vinyl"`, or `"cinema"`.
    #[serde(default)]
    pub finish_mix: Option<String>,
    /// Undo or redo the last project step.
    pub undo: Option<bool>,
    pub redo: Option<bool>,
    /// Open the Settings / API keys / Audio dialog.
    pub open_settings: Option<bool>,
    /// Start a fresh blank project.
    pub new_project: Option<bool>,
    /// Switch between Pulse mode (`true`: BPM/bars/grid) and Free time (`false`: continuous seconds).
    pub pulse_mode: Option<bool>,
    /// Enable or disable grid snapping in Pulse mode.
    pub snap: Option<bool>,
    /// Enable or disable the playback metronome click.
    pub metronome: Option<bool>,
    /// Enable or disable timeline follow-playhead mode.
    pub follow: Option<bool>,
    /// Enable or disable the timeline draw tool.
    pub draw_tool: Option<bool>,
    /// Arm a track by name for recording (or `""` to disarm).
    pub arm_track: Option<String>,
    /// Start or stop recording: `"notes"`, `"audio"`, `"sketch"`, or `"stop"`.
    pub record: Option<String>,
    /// Enable or disable live input monitoring.
    pub monitoring: Option<bool>,
    /// Capture the last 4 seconds of sounding audio (Shesha Remainder) into a project sound.
    pub capture_remainder: Option<bool>,
    /// Start a tailored Guide Song Blueprint from a creative vision string.
    pub start_blueprint: Option<String>,
    /// Clear the conversation history (keeps the musical piece intact).
    pub clear_chat: Option<bool>,
    /// Act on the currently open Before/After preview: `"keep"`, `"discard"`, `"before"`, or `"after"`.
    pub preview_decision: Option<String>,
    /// Loop and seek to a named section in `[sections.*]`.
    pub loop_section: Option<String>,
    /// Trigger one-click Field Auto-Weave (STFT Sound + Cadence warp, gravity, orbits).
    pub field_auto_weave: Option<bool>,
    /// Reveal an automation lane on the timeline (`"gain_db"`, `"instrument.cutoff_hz"`, or `"track:param"`).
    pub show_automation: Option<String>,
    /// Open the Sound Maker in a specific mode: `"text"`, `"transform"`, `"blend"`, `"sketch"`, or `"variations"`.
    pub open_sound_maker: Option<String>,
    /// Open or close the Songkits Blender in Studio or its focus card in Guide.
    pub open_songkits: Option<bool>,
    /// Immediately blend 1..3 Songkits (slugs or fuzzy artist/song names) into the project with auto Field Cross-Warp.
    pub blend_songkits: Option<Vec<String>>,
    /// Add a 2-track Field-linked revolutionary percussion ensemble: `"indian_sacred"` or `"neural_swarm"`.
    pub add_perc_ensemble: Option<String>,
}

#[derive(Debug)]
pub struct Outcome {
    pub answer: String,
    pub committed: bool,
    pub usage: Usage,
    /// The unkept draft, when the request asked for a preview and the draft changed.
    /// Boxed to keep `Outcome` small for hosts that send it over channels.
    pub pending: Option<Box<PendingChange>>,
    /// Live DAW actions requested via `control_studio` (mode switches, views, transport, export, etc.).
    pub studio_actions: Vec<StudioAction>,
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

impl StudioAction {
    fn melody_target(
        &self,
        project: &Project,
        selection: Option<(&str, Option<usize>)>,
        eligible: impl Fn(&str, &nada_core::project::Track) -> bool,
    ) -> Result<(String, Option<usize>)> {
        use nada_core::project::Clip;
        let selected = match self.select_track.as_deref() {
            Some(name) => Some((
                name,
                selection
                    .filter(|(active, _)| *active == name)
                    .and_then(|(_, clip)| clip),
            )),
            None => selection,
        };
        selected
            .or_else(|| {
                project.order.iter().find_map(|name| {
                    let t = &project.tracks[name];
                    (eligible(name, t)
                        && t.clips
                            .iter()
                            .any(|c| matches!(c, Clip::Notes(n) if !n.notes.trim().is_empty())))
                    .then_some((name.as_str(), None))
                })
            })
            .map(|(name, clip)| (name.to_owned(), clip))
            .ok_or_else(|| "Kies een spoor met een melodie.".into())
    }

    /// Keep a selected clip scoped. Without a clip selection, shape the named track.
    pub fn apply_orbit(
        &self,
        project: &mut Project,
        selection: Option<(&str, Option<usize>)>,
    ) -> Result<Option<String>> {
        Ok(self
            .apply_orbit_with_cue(project, selection)?
            .map(|(summary, _)| summary))
    }

    /// Return the summary and the first transformed clip's beat on the timeline.
    pub fn apply_orbit_with_cue(
        &self,
        project: &mut Project,
        selection: Option<(&str, Option<usize>)>,
    ) -> Result<Option<(String, f64)>> {
        use nada_core::{orbit_rhythm::transform_clip_for_instrument, project::Clip};
        let Some(settings) = self.orbit_rhythm else {
            return Ok(None);
        };
        let (name, selected) = self.melody_target(project, selection, |_, _| true)?;
        let mut next = project.clone();
        let bar = next.beats_per_bar();
        let track = next
            .tracks
            .get_mut(&name)
            .ok_or_else(|| format!("Onbekend spoor {name:?}."))?;
        let mut first_beat = f64::INFINITY;
        let mut collisions = 0;
        let mut written = 0;
        for (index, clip) in track.clips.iter_mut().enumerate() {
            if selected.is_some_and(|target| target != index) {
                continue;
            }
            if let Clip::Notes(notes) = clip
                && !notes.notes.trim().is_empty()
            {
                let report = transform_clip_for_instrument(
                    notes,
                    bar,
                    next.tempo_bpm,
                    settings,
                    track.instrument.as_ref(),
                )?;
                written += notes.notes.lines().count();
                if written > nada_core::project::MAX_WRITTEN_EVENTS {
                    return Err(
                        "Deze herhaling is te lang om uit te schrijven. Kies één kortere clip."
                            .into(),
                    );
                }
                collisions += report.collision_beats.len();
                first_beat = first_beat.min(notes.start_beats);
            }
        }
        if !first_beat.is_finite() {
            return Err("Kies een clip met een melodie.".into());
        }
        next.validate()?;
        *project = next;
        Ok(Some((
            format!(
                "Tijdskristal · {name} · {} · {collisions} keer samen",
                settings.ratio.label_nl()
            ),
            first_beat,
        )))
    }

    /// Apply both voice choices as a single draft. An explicit track overrides the host selection.
    pub fn apply_chant(
        &self,
        project: &mut Project,
        selection: Option<(&str, Option<usize>)>,
    ) -> Result<Option<String>> {
        use nada_core::{
            mix_breath::{TrackMixRole, classify_track_role},
            samaveda::apply_samavikara_project,
        };
        if self.chant_school.is_none() && self.samavikara.is_none() {
            return Ok(None);
        }
        let mut draft = project.clone();
        let mut summary = Vec::new();
        if let Some(school) = self.chant_school {
            draft.chant_school = Some(school.slug().into());
            summary.push(format!("Stemkleur · {}", school.label_nl()));
        }
        if let Some(op) = self.samavikara {
            let (name, clip) = self.melody_target(&draft, selection, |name, t| {
                !matches!(
                    classify_track_role(name, t),
                    TrackMixRole::Foundation | TrackMixRole::Rhythm
                )
            })?;
            summary.push(apply_samavikara_project(&mut draft, &name, clip, op)?);
        }
        draft.validate()?;
        *project = draft;
        Ok(Some(summary.join(" · ")))
    }

    pub fn changes_klankreis(&self) -> bool {
        self.set_tuning.is_some()
            || self.set_ascent.is_some()
            || self.set_raga.is_some()
            || self.set_tanpura.is_some()
            || self.apply_sadhana_arc == Some(true)
    }

    /// Apply the arc first and let explicit choices in the same action override it.
    pub fn apply_klankreis(&self, project: &mut Project) {
        if self.apply_sadhana_arc == Some(true) {
            let start = project.ascent.unwrap_or(0.0);
            let peak = self.set_ascent.or(project.ascent).unwrap_or(0.5);
            nada_core::nada_yoga::apply_sadhana_arc(project, start, peak);
        }
        if let Some(tuning) = &self.set_tuning {
            project.tuning = Some(tuning.clone());
        }
        if let Some(ascent) = self.set_ascent {
            project.ascent = Some(ascent);
        }
        if let Some(raga) = &self.set_raga {
            project.raga = Some(raga.clone());
        }
        if let Some(enabled) = self.set_tanpura {
            project.tanpura.get_or_insert_with(Default::default).enabled = enabled;
        }
    }
}

/// Current listening lesson. Step numbers are one-based in the host protocol.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct JourneyContext {
    pub journey_key: nada_core::journey::JourneyKey,
    pub step_id: String,
    pub step: usize,
    pub instruction_nl: String,
    pub open_question_nl: String,
}

/// What the musician is looking at, so "this", "here" and "what I selected" resolve.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct StudioContext {
    /// The host is working on an in-memory sketch before a project has been opened.
    pub unsaved_sketch: bool,
    pub journey: Option<JourneyContext>,
    pub surface: Option<String>,
    pub kweek_ground: Option<String>,
    pub story: Option<String>,
    /// The current Guide plan, including part roles and linked project tracks.
    pub plan: Option<GuidePlan>,
    pub hovered_title: Option<String>,
    pub hovered_body: Option<String>,
    pub selected_device: Option<String>,
    pub selected_track: Option<String>,
    pub selected_clips: Vec<String>,
    pub selected_section: Option<String>,
    /// Start and end in quarter-note beats.
    pub loop_range: Option<(f64, f64)>,
    pub playhead_beats: Option<f64>,
    pub free_mode: bool,
    pub armed_track: Option<String>,
    pub guided_mode: bool,
    pub view: Option<String>,
    pub mentor_level: Option<String>,
    pub guide_step: Option<String>,
    pub playing: bool,
    pub stillness: bool,
    #[serde(default)]
    pub active_masters: Vec<String>,
    pub klankreis: bool,
    pub tuning: Option<String>,
    pub raga: Option<String>,
    pub ascent: Option<f64>,
    pub tanpura_active: bool,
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
    fn turn_content(
        &self,
        draft_text: &str,
        plan: Option<&GuidePlan>,
        prompt: &str,
        agy: bool,
    ) -> Vec<Value> {
        let mut content = vec![json!({"type":"text","text":format!("{SNAPSHOT}{draft_text}")})];
        let brief = match plan {
            Some(plan) => self.brief_with_plan(Some(plan)),
            None => self.brief(),
        };
        if let Some(brief) = brief {
            content.push(json!({"type":"text","text":brief}));
        }
        let masters = compose_master_prompt(&self.studio.active_masters)
            .or_else(|| agy.then(|| masters::NO_MASTERS_PROMPT.to_owned()));
        if let Some(masters) = masters {
            content.push(json!({"type":"text","text":masters}));
        }
        content.push(json!({"type":"text","text":prompt}));
        content
    }

    /// The text that travels with the prompt, or None when there is nothing to add.
    fn brief(&self) -> Option<String> {
        self.brief_with_plan(None)
    }

    fn brief_with_plan(&self, project_plan: Option<&GuidePlan>) -> Option<String> {
        let studio = &self.studio;
        let mut lines = Vec::new();
        if let Some(plan) = project_plan.or(studio.plan.as_ref())
            && let Ok(plan) = serde_json::to_string(plan)
        {
            lines.push(format!(
                "Current GuidePlan (keep the musician's agreed choices): {plan}"
            ));
        }
        if let Some(lesson) = &studio.journey {
            lines.push(format!(
                "Leer Nada, reis {} · {}, stap {}: {} Open luistervraag: {} Begeleid de maker in warm Nederlands. Benoem één hoorbaar detail uit het stuk, geef ruimte voor diens antwoord en laat een muzikale ingreep eerst in PROEF horen.",
                lesson.journey_key.slug(), lesson.journey_key.bead.name_nl(), lesson.step, lesson.instruction_nl, lesson.open_question_nl
            ));
        }
        if studio.klankreis
            || studio.tuning.is_some()
            || studio.raga.is_some()
            || studio.ascent.is_some()
            || studio.tanpura_active
        {
            lines.push(format!(
                "Klankreis: {}, tuning: {}, raga: {}, ascent: {}, tanpura_active: {}",
                studio.klankreis,
                studio.tuning.as_deref().unwrap_or("12tet"),
                studio.raga.as_deref().unwrap_or("(from ascent)"),
                studio
                    .ascent
                    .map_or_else(|| "(unset)".into(), |value| value.to_string()),
                studio.tanpura_active,
            ));
        }
        if studio.klankreis {
            lines.push(
                "Klankreis (Nada Yoga): compose with 22_shruti pure intonation anchored by a living tanpura ground tone. Give rising and falling lines distinct Arohana/Avarohana phrasing and shape swells into 0.1 Hz breathing arcs. Use the four-phase SadhanaArc: Uit stilte -> Eerste pols -> Volle stroom -> Terug naar rust. Offer major changes for listening in PROEF. Speak only in warm, plain Dutch, with zero Sanskrit jargon and no em dashes. Describe what the musician hears: grondtoon, reine klank, ademruimte and the pull toward home."
                    .into(),
            );
        }
        if let Some(surface) = &studio.surface {
            lines.push(format!("Active workspace: {surface}"));
        }
        if studio.unsaved_sketch {
            lines.push(
                "You are working on the unsaved Start sketch. No user project file has been saved to disk yet. Never claim you saved or opened a project file. A draft is a proposal the musician can open as a new piece."
                    .into(),
            );
        }
        for (name, value) in [
            ("Kweek ground", &studio.kweek_ground),
            ("Start story", &studio.story),
            ("Info View title", &studio.hovered_title),
            ("Info View explanation", &studio.hovered_body),
            ("Selected device", &studio.selected_device),
        ] {
            if let Some(value) = value {
                lines.push(format!("{name}: {value}"));
            }
        }
        if studio.guided_mode {
            if studio.surface.is_none() {
                lines.push(
                    "Active workspace mode: Guide mode (single-focus AI-directed flow)".into(),
                );
            }
            if let Some(step) = &studio.guide_step {
                lines.push(format!("Current Guide step: {step}"));
            }
            if let Some(lvl) = &studio.mentor_level {
                lines.push(format!("Mentor level: {lvl}"));
            }
        } else if let Some(view) = &studio.view {
            if studio.surface.is_some() {
                lines.push(format!("Studio view: {view}"));
            } else {
                lines.push(format!("Active workspace mode: Studio mode ({view} view)"));
            }
        }
        if studio.stillness {
            lines.push("Stillness full-screen listening mode is active.".into());
        }
        if studio.playing {
            lines.push("Transport is currently playing.".into());
        }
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
                "{CONTEXT} \"This\", \"here\" and \"what I selected\" mean it.\n- {}",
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
    /// Identifies this live conversation, including clones used by a request worker.
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    /// User-facing turns, excluding project snapshots, context and tool traffic.
    pub fn visible_turns(&self) -> Vec<(String, String)> {
        let mut turns = Vec::new();
        let mut current = None;
        for message in &self.messages {
            let Some(content) = message["content"].as_array() else {
                continue;
            };
            let texts = content
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str());
            match message["role"].as_str() {
                Some("user") => {
                    let mut texts = texts.rev();
                    let Some(prompt) = texts.next() else { continue };
                    // The current format stores the prompt in its own block.
                    // Tool results use the user role without any top-level text.
                    let prompt = if texts.next().is_some() {
                        strip_legacy_guide_prefix(prompt.trim())
                    } else {
                        visible_prompt(prompt)
                    };
                    if !prompt.is_empty() {
                        if let Some(turn) = current.take() {
                            turns.push(turn);
                        }
                        current = Some((prompt.to_owned(), String::new()));
                    }
                }
                Some("assistant") if !content.iter().any(|block| block["type"] == "tool_use") => {
                    if let Some((_, answer)) = &mut current {
                        *answer = texts.collect::<Vec<_>>().join("\n");
                    }
                }
                _ => {}
            }
        }
        turns.extend(current);
        turns
    }
    /// Keep a successful answer given by the host's local controls in the same thread.
    pub fn record_local_reply(&mut self, prompt: &str, answer: &str) {
        self.messages.extend([
            json!({"role": "user", "content": [{"type": "text", "text": prompt}]}),
            json!({"role": "assistant", "content": [{"type": "text", "text": answer}]}),
        ]);
    }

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
        self.ask_in_draft(
            Draft::open(dir)?,
            prompt,
            options,
            direction,
            generate,
            emit,
        )
    }

    /// Continue editing the proposal the musician is hearing, with its original commit base.
    pub fn ask_refining(
        &mut self,
        change: &PendingChange,
        prompt: &str,
        options: AskOptions<'_>,
        direction: &Direction,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        emit: impl FnMut(Update),
    ) -> Result<Outcome> {
        if !direction.preview_only {
            return Err("Beluister een aangepast voorstel voordat je het bewaart.".into());
        }
        self.ask_in_draft(
            Draft::refine(change)?,
            prompt,
            options,
            direction,
            generate,
            emit,
        )
    }

    fn ask_in_draft(
        &mut self,
        draft: Draft<'_>,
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
        self.run_draft(
            draft,
            prompt,
            &api,
            direction,
            generate,
            emit,
            options.cancel,
        )
    }

    /// Store the history in `<dir>/chat.json`, without snapshots or thinking.
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut messages = self.messages.clone();
        condense(&mut messages);
        static NEXT_SAVE: AtomicU64 = AtomicU64::new(0);
        let text = serde_json::to_string_pretty(&messages).map_err(|e| e.to_string())?;
        let save = NEXT_SAVE.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!(".{CHAT_FILE}.tmp-{}-{save}", std::process::id()));
        if let Err(e) =
            fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, dir.join(CHAT_FILE)))
        {
            let _ = fs::remove_file(&temporary);
            return Err(format!("Could not save the chat ({e})."));
        }
        Ok(())
    }

    /// The chat saved for this project, or an empty one when there is none.
    pub fn load(dir: &Path) -> Result<Self> {
        let mut path = dir.join(CHAT_FILE);
        let read = fs::read_to_string(&path).or_else(|error| {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(error);
            }
            path = dir.join(".nada").join(CHAT_FILE);
            fs::read_to_string(&path)
        });
        let text = match read {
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
        Ok(Self {
            messages,
            ..Self::default()
        })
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
        self.run_draft(
            Draft::open(dir)?,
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

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn run_controlled(
        &mut self,
        dir: &Path,
        prompt: &str,
        api: &Messages,
        direction: &Direction,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        emit: impl FnMut(Update),
        cancel: Option<&AtomicBool>,
    ) -> Result<Outcome> {
        self.run_draft(
            Draft::open(dir)?,
            prompt,
            api,
            direction,
            generate,
            emit,
            cancel,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_draft(
        &mut self,
        mut draft: Draft<'_>,
        prompt: &str,
        api: &Messages,
        direction: &Direction,
        generate: impl Fn(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
        mut emit: impl FnMut(Update),
        cancel: Option<&AtomicBool>,
    ) -> Result<Outcome> {
        let dir = draft.dir;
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
        let mut direction = direction.clone();
        let mut project = Project::parse(&draft.text).ok();
        if let Some(project) = &project {
            let studio = &mut direction.studio;
            studio.tuning = studio.tuning.take().or_else(|| project.tuning.clone());
            studio.raga = studio.raga.take().or_else(|| project.raga.clone());
            studio.ascent = studio.ascent.or(project.ascent);
            studio.tanpura_active |= project.tanpura.as_ref().is_some_and(|t| t.enabled);
        }
        let project_plan = project.as_ref().and_then(|project| project.plan.as_ref());
        let context_plan = direction
            .studio
            .plan
            .as_ref()
            .filter(|_| project_plan.is_none());
        let content = direction.turn_content(
            &draft.text,
            project_plan,
            prompt,
            api.provider == AssistantProvider::Agy,
        );
        messages.push(json!({"role":"user","content":content}));
        let mut usage = Usage::default();
        let mut rounds = 0;
        let mut studio_actions = Vec::new();
        let response = (|| {
            loop {
                let mut turn = api.turn(
                    self.session_id,
                    &system,
                    &tools,
                    &messages,
                    &mut usage,
                    &mut emit,
                    cancel,
                )?;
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
                                let before = draft.text.clone();
                                results.push(tools::run(
                                    &mut draft,
                                    &mut studio_actions,
                                    context_plan,
                                    block,
                                    error.as_deref(),
                                    label,
                                    &api.key,
                                    &generate,
                                    &mut emit,
                                )?);
                                if before != draft.text
                                    && let Ok(next) = Project::parse(&draft.text)
                                {
                                    let summary = diff::live_step_summary(project.as_ref(), &next);
                                    project = Some(next);
                                    emit(Update::LiveDraft {
                                        proposed_text: draft.text.clone(),
                                        summary: messages::redact(&summary, &api.key),
                                    });
                                }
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
                        let current_plan = std::cell::OnceCell::new();
                        let answer = reply::finish_reply_text(&mut turn.content, || {
                            current_plan
                                .get_or_init(|| {
                                    Project::parse(&draft.text)
                                        .ok()
                                        .and_then(|project| project.plan)
                                })
                                .as_ref()
                                .or(context_plan)
                        });
                        let answer = messages::redact(&answer, &api.key);
                        let (committed, pending) = if direction.preview_only {
                            if draft.turn_changed() {
                                (false, Some(Box::new(draft.pending())))
                            } else {
                                draft.discard_preview_files();
                                (false, None)
                            }
                        } else if draft.refining() {
                            (false, None)
                        } else {
                            (draft.commit()?, None)
                        };
                        messages.push(json!({"role":"assistant","content":turn.content}));
                        self.messages = messages;
                        return Ok((answer, committed, pending, studio_actions));
                    }
                    _ => return Err(format!("{label} stopped before completing the request.")),
                }
            }
        })();
        match response {
            Ok((answer, committed, pending, studio_actions)) => {
                emit(Event::Final(answer.clone()).into());
                emit(Event::Usage(usage).into());
                Ok(Outcome {
                    answer,
                    committed,
                    usage,
                    pending,
                    studio_actions,
                })
            }
            Err(error) => {
                emit(Event::Usage(usage).into());
                let error = if direction.preview_only {
                    draft.discard_preview_files();
                    error
                } else {
                    draft.failure(error)
                };
                Err(messages::redact(&error, &api.key))
            }
        }
    }
}

fn visible_prompt(text: &str) -> &str {
    let mut text = text.trim();
    if text == SNAPSHOT_OMITTED {
        return "";
    }
    if text.starts_with(SNAPSHOT) {
        // TOML may have its own blank lines. The longest valid TOML prefix
        // before the separator ends at the boundary with the context or prompt.
        text = text
            .rmatch_indices("\n\n")
            .find(|(at, _)| {
                text.get(SNAPSHOT.len()..*at)
                    .is_some_and(|prefix| prefix.parse::<toml_edit::DocumentMut>().is_ok())
            })
            .map_or("", |(at, _)| text[at + 2..].trim_start());
    }
    if text.starts_with(CONTEXT) {
        text = text
            .split_once("\n\n")
            .map_or("", |(_, rest)| rest.trim_start());
        if text.starts_with("Boldness: subtle.") || text.starts_with("Boldness: strange.") {
            text = text
                .split_once("\n\n")
                .map_or("", |(_, rest)| rest.trim_start());
        }
    }
    strip_legacy_guide_prefix(text.trim())
}

fn strip_legacy_guide_prefix(text: &str) -> &str {
    if text.starts_with("[Guide Mode | ") || text.starts_with("[Guided Song Blueprint:") {
        text.split_once("\n\n")
            .map_or(text, |(_, rest)| rest.trim())
    } else {
        text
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
        let last_text = content.iter().rposition(|block| block["type"] == "text");
        let mut index = 0;
        content.retain(|block| {
            let is_brief = !assistant
                && Some(index) != last_text
                && block["type"] == "text"
                && block["text"].as_str().is_some_and(|text| {
                    text.starts_with(CONTEXT)
                        || text.starts_with("Boldness: ")
                        || text.starts_with(masters::PROMPT_HEADING)
                });
            index += 1;
            !is_brief
                && !matches!(
                    block["type"].as_str(),
                    Some("thinking" | "redacted_thinking")
                )
        });
        if !assistant {
            let last_text = content.iter().rposition(|block| block["type"] == "text");
            for (index, block) in content.iter_mut().enumerate() {
                if let Some((summary, _)) = masters::tool_master_brief(block) {
                    block["content"] = summary.to_owned().into();
                }
                if block["type"] != "text" {
                    continue;
                }
                let Some(text) = block["text"].as_str() else {
                    continue;
                };
                if text.starts_with(SNAPSHOT) {
                    let prompt = if Some(index) == last_text {
                        visible_prompt(text)
                    } else {
                        ""
                    };
                    block["text"] = if prompt.is_empty() {
                        SNAPSHOT_OMITTED
                    } else {
                        prompt
                    }
                    .into();
                }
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
        let sounds =
            draft.make_sound(request, options, SoundSourceSelection::Musician, generate)?;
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
