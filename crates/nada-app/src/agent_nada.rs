use super::*;
use crate::{cloud::AskProject, info_view::HoverInfo};
use egui::{Frame, Id, RichText, ScrollArea, Stroke, TextEdit};
use nada_agent::{
    AssistantProvider, Boldness, Conversation, Direction, StudioContext, parse_reply_tags,
};
use std::{fs, io, path::Path, sync::mpsc::TryRecvError};

const INPUT_ID: &str = "agent_nada_input";
const STEM_PROOF_PROMPT: &str = "Maak mijn stemzin iets gladder met een zachte hoge plank en lichte compressie op het stemspoor. Zet een PROEF klaar. Mijn opname blijft lokaal.";

fn requests_voice_proof(prompt: &str) -> bool {
    let prompt = prompt.to_lowercase();
    ["glad", "zacht", "smooth", "proef"]
        .iter()
        .any(|word| prompt.contains(word))
}

#[path = "agent_masters.rs"]
mod masters;

#[derive(Default)]
pub(super) struct AgentTurn {
    pub(super) prompt: String,
    pub(super) answer: String,
    pub(super) result: String,
    pub(super) thinking: String,
    steps: Vec<AgentStep>,
    pub(super) stopped: bool,
    pub(super) error: Option<String>,
    cost: Option<String>,
    start_proposal: Option<Box<Project>>,
    pub(super) voice: Option<SpokenIdea>,
}

struct AgentStep {
    label: String,
    done: bool,
}

impl AgentTurn {
    fn record_step(&mut self, label: String, done: bool) {
        if done && let Some(step) = self.steps.last_mut() {
            *step = AgentStep { label, done };
        } else {
            if self.steps.len() == 8 {
                self.steps.remove(0);
            }
            self.steps.push(AgentStep { label, done });
        }
    }

    fn draw_steps(&self, ui: &mut Ui, reduced_motion: bool) {
        for step in &self.steps {
            let intensity = if step.done || reduced_motion {
                0.78
            } else {
                0.64 + 0.36 * agent_pulse(ui.ctx())
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 18.;
                glyphs::agent_step(ui, step.done, intensity);
                ui.label(small(&step.label).color(if step.done { BONE } else { GOLD }));
            });
        }
    }
}

pub(super) struct LiveAgentDraft {
    pub(super) doc: Arc<Document>,
    pub(super) current: Arc<nada_core::live::ProposalToken>,
}

pub(super) struct SpokenIdea {
    after_turn: usize,
    serial: usize,
    pub(super) frames: Arc<[nada_core::Frame]>,
    saved: bool,
}

fn spoken_ideas_dir(dir: &Path) -> PathBuf {
    dir.join(".nada").join("spoken-ideas")
}

fn spoken_idea_names(dir: &Path) -> io::Result<Vec<(usize, usize, PathBuf)>> {
    let entries = match fs::read_dir(spoken_ideas_dir(dir)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if let Some((after_turn, serial)) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".wav"))
            .and_then(|stem| stem.split_once('-'))
            .and_then(|(turn, serial)| {
                Some((turn.parse::<usize>().ok()?, serial.parse::<usize>().ok()?))
            })
        {
            names.push((after_turn, serial, path));
        }
    }
    names.sort_unstable();
    Ok(names)
}

fn read_spoken_idea(path: &Path) -> Result<Arc<[nada_core::Frame]>, String> {
    let mut reader = hound::WavReader::open(path).map_err(|error| error.to_string())?;
    let format = reader.spec();
    if format.sample_rate != nada_core::SAMPLE_RATE
        || format.channels != 2
        || format.sample_format != hound::SampleFormat::Float
    {
        return Err("Onbekend formaat voor gesproken idee.".into());
    }
    let mut frames = Vec::new();
    let mut samples = reader.samples::<f32>();
    while let Some(left) = samples.next() {
        let right = samples.next().ok_or("Onvolledige stemopname.")?;
        frames.push([
            left.map_err(|error| error.to_string())?,
            right.map_err(|error| error.to_string())?,
        ]);
    }
    Ok(frames.into())
}

#[derive(Clone, Copy)]
enum AgentPhase {
    Reading,
    Thinking,
    Applying,
}

struct AgentJob {
    lesson: Option<StepSnapshot>,
    rx: Receiver<cloud::Reply>,
    cancel: Arc<AtomicBool>,
    started_at: Instant,
    phase: AgentPhase,
    provider: AssistantProvider,
    from_sketch: bool,
    base: Option<Arc<Document>>,
    manual_selection: bool,
    live_off: bool,
    original_track: Option<Channel>,
    original_clip: Option<usize>,
    original_clips: BTreeSet<(String, usize)>,
    original_section: Option<String>,
    prior_proposal: Option<String>,
    panic_generation: u64,
}

pub(super) struct AgentNada {
    pub(super) open: bool,
    pub(super) focus: bool,
    pub(super) conversation: Conversation,
    pub(super) messages: Vec<AgentTurn>,
    input: String,
    chat_draft: Option<String>,
    pub(super) pinned_info: Option<HoverInfo>,
    pub(super) boldness: Boldness,
    pub(super) active_masters: Vec<String>,
    pub klankreis: bool,
    pub(super) masters_open: bool,
    pub(super) masters_query: String,
    masters_focus: bool,
    job: Option<AgentJob>,
    waiting_prompt: Option<(String, u64)>,
    provider: AssistantProvider,
    configured: bool,
    launch_settings: Option<(String, String)>,
    #[cfg(test)]
    mock_worker: Option<MockWorker>,
    #[cfg(test)]
    pub(crate) force_offline: bool,
}

impl Default for AgentNada {
    fn default() -> Self {
        Self {
            open: false,
            focus: false,
            conversation: Conversation::default(),
            messages: Vec::new(),
            input: String::new(),
            chat_draft: None,
            pinned_info: None,
            boldness: Boldness::default(),
            active_masters: Vec::new(),
            klankreis: false,
            masters_open: false,
            masters_query: String::new(),
            masters_focus: false,
            job: None,
            waiting_prompt: None,
            provider: AssistantProvider::Auto,
            configured: false,
            launch_settings: None,
            #[cfg(test)]
            mock_worker: None,
            #[cfg(test)]
            force_offline: false,
        }
    }
}

impl AgentNada {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.waiting_prompt.is_some()
    }

    fn phase_label(&self, guide: bool) -> Option<String> {
        if self.waiting_prompt.is_some() {
            return Some("Wacht tot je stuk is opgeslagen…".into());
        }
        let job = self.job.as_ref()?;
        let elapsed = job.started_at.elapsed();
        let label = match job.phase {
            AgentPhase::Reading if elapsed < Duration::from_millis(350) => "Leest je stuk…",
            AgentPhase::Applying => "Past spoor aan…",
            _ if !guide && job.provider == AssistantProvider::Agy => "Agent Nada (AGY) denkt na…",
            _ => "Agent Nada denkt na…",
        };
        Some(format!("{label} ({}s)", elapsed.as_secs()))
    }

    fn provider_label(&self) -> &'static str {
        match self.job.as_ref().map_or(self.provider, |job| job.provider) {
            AssistantProvider::Agy if nada_agent::agy_is_warm() => "AGY · warm",
            AssistantProvider::Agy => "AGY",
            AssistantProvider::Anthropic => "Claude",
            AssistantProvider::Gemini => "Gemini",
            AssistantProvider::OpenAI => "OpenAI",
            AssistantProvider::Auto => "Automatisch",
        }
    }
}

pub(super) fn agent_pulse(ctx: &Context) -> f32 {
    ctx.input(|i| (0.5 + 0.5 * (i.time * 6.0).sin()) as f32)
}

impl Studio {
    pub(super) fn sync_agent_provider(&mut self) {
        let model = nonempty(&self.prefs.model);
        let chosen = self.prefs.provider.parse().unwrap_or_default();
        let provider = if self.fake_agent_endpoint().is_some() && chosen == AssistantProvider::Auto
        {
            AssistantProvider::Anthropic
        } else {
            nada_agent::resolve_provider(chosen, model).unwrap_or(chosen)
        };
        self.agent_nada.configured = self.fake_agent_endpoint().is_some()
            || match provider {
                AssistantProvider::Agy => true,
                AssistantProvider::Gemini => {
                    nada_gen::api_key("GEMINI_API_KEY").ok().flatten().is_some()
                }
                AssistantProvider::OpenAI => {
                    nada_gen::api_key("OPENAI_API_KEY").ok().flatten().is_some()
                }
                _ => nada_gen::api_key("ANTHROPIC_API_KEY")
                    .ok()
                    .flatten()
                    .is_some(),
            };
        let settings = (self.prefs.model.clone(), self.prefs.effort.clone());
        if self.agent_nada.provider != provider
            || self.agent_nada.launch_settings.as_ref() != Some(&settings)
        {
            if self.agent_nada.launch_settings.is_some() {
                self.cancel_ask();
                self.reset_agent_process();
            }
            self.agent_nada.provider = provider;
            self.agent_nada.launch_settings = Some(settings);
            self.warm_agent_process();
        }
    }

    fn fake_agent_endpoint(&self) -> Option<String> {
        std::env::var("NADA_FAKE_AI")
            .ok()
            .map(|root| format!("{root}/v1/messages"))
    }

    fn warm_agent_process(&self) {
        if self.agent_nada.provider == AssistantProvider::Agy
            && !cfg!(test)
            && self.fake_agent_endpoint().is_none()
            && std::env::var_os("NADA_OUTPUT").is_none_or(|output| output != "null")
        {
            nada_agent::warm_agy(nonempty(&self.prefs.model), nonempty(&self.prefs.effort));
        }
    }

    pub(super) fn reset_agent_process(&self) {
        if !cfg!(test) {
            nada_agent::reset_agy();
        }
    }

    pub(super) fn save_agent_chat(&mut self, dir: &Path) {
        if let Err(error) = self.agent_nada.conversation.save(dir) {
            self.error(format!("Gesprek opslaan mislukt. {error}"));
            return;
        }
        if let Err(error) = self.save_spoken_ideas(dir) {
            self.error(format!("Gesproken idee opslaan mislukt. {error}"));
        }
    }

    fn save_spoken_ideas(&mut self, dir: &Path) -> Result<(), String> {
        let folder = spoken_ideas_dir(dir);
        for voice in self
            .agent_nada
            .messages
            .iter_mut()
            .filter_map(|turn| turn.voice.as_mut())
            .filter(|voice| !voice.saved)
        {
            let take = crate::voice_mic::VoiceTake {
                rate: nada_core::SAMPLE_RATE,
                channels: 2,
                frames: voice.frames.clone(),
            };
            let wav = crate::project_io::voice_wave(&take)?;
            fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
            let path = folder.join(format!("{}-{}.wav", voice.after_turn, voice.serial));
            let temp = path.with_extension("wav.tmp");
            fs::write(&temp, wav)
                .and_then(|()| fs::rename(&temp, path))
                .map_err(|error| error.to_string())?;
            voice.saved = true;
        }
        Ok(())
    }

    fn load_spoken_ideas(&mut self, dir: &Path) {
        let names = match spoken_idea_names(dir) {
            Ok(names) => names,
            Err(error) => {
                self.error(format!("Gesproken ideeën openen mislukt. {error}"));
                return;
            }
        };
        let mut inserted = 0;
        for (after_turn, serial, path) in names {
            match read_spoken_idea(&path) {
                Ok(frames) => {
                    let index = after_turn
                        .saturating_add(inserted)
                        .min(self.agent_nada.messages.len());
                    self.agent_nada.messages.insert(
                        index,
                        AgentTurn {
                            prompt: "Gesproken idee".into(),
                            voice: Some(SpokenIdea {
                                after_turn,
                                serial,
                                frames,
                                saved: true,
                            }),
                            ..Default::default()
                        },
                    );
                    inserted += 1;
                }
                Err(error) => self.error(format!("Gesproken idee openen mislukt. {error}")),
            }
        }
    }

    pub(super) fn load_agent_chat(&mut self, dir: &Path) {
        self.cancel_ask();
        self.reset_agent_process();
        self.agent_nada.input.clear();
        self.agent_nada.chat_draft = None;
        self.agent_nada.pinned_info = None;
        self.agent_nada.conversation = Conversation::load(dir).unwrap_or_else(|error| {
            self.error(format!("Gesprek openen mislukt. {error}"));
            Conversation::default()
        });
        self.agent_nada.messages = self
            .agent_nada
            .conversation
            .visible_turns()
            .into_iter()
            .map(|(prompt, answer)| AgentTurn {
                prompt,
                answer,
                ..Default::default()
            })
            .collect();
        self.load_spoken_ideas(dir);
        self.warm_agent_process();
    }

    pub(super) fn new_chat(&mut self) {
        self.reset_agent_chat();
        if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
            let cleared = spoken_idea_names(&dir).and_then(|files| {
                files
                    .into_iter()
                    .try_for_each(|(_, _, path)| fs::remove_file(path))
            });
            if let Err(error) = cleared {
                self.error(format!("Gesproken ideeën wissen mislukt. {error}"));
            }
            self.save_agent_chat(&dir);
        }
        self.warm_agent_process();
    }

    pub(super) fn reset_agent_chat(&mut self) {
        self.cancel_ask();
        self.reset_agent_process();
        self.clear_agent_idea_capture();
        self.agent_nada.messages.clear();
        self.agent_nada.conversation = Conversation::default();
        self.agent_nada.pinned_info = None;
        self.agent_nada.input.clear();
        self.agent_nada.chat_draft = None;
    }

    pub(super) fn silence_agent_canvas(&mut self) {
        if self.live_agent_draft.is_some() {
            self.cancel_ask();
        } else if let Some(job) = &mut self.agent_nada.job {
            job.live_off = true;
        }
    }

    pub(super) fn cancel_ask(&mut self) {
        self.agent_nada.waiting_prompt = None;
        if let Some(job) = self.agent_nada.job.take() {
            job.cancel.store(true, Ordering::Release);
            if self.take_live_draft().is_some() {
                self.rollback_live_draft(&job);
            }
            if job.provider == AssistantProvider::Agy {
                self.reset_agent_process();
            }
            if let Some(turn) = self.agent_nada.messages.last_mut() {
                turn.stopped = true;
            }
        }
    }

    pub(super) fn edit_sound_prompt(&mut self) {
        if self.agent_nada.chat_draft.is_none() {
            self.agent_nada.chat_draft = Some(std::mem::replace(
                &mut self.agent_nada.input,
                self.sound.prompt.clone(),
            ));
        }
        self.set_sounds_drawer(false);
        self.agent_nada.open = true;
        self.agent_nada.focus = true;
    }

    pub(super) fn return_to_agent_chat(&mut self) {
        if let Some(draft) = self.agent_nada.chat_draft.take() {
            self.agent_nada.input = draft;
        }
    }

    pub(super) fn open_agent_nada(&mut self) {
        self.return_to_agent_chat();
        self.agent_nada.open = self.on_start() || self.main_mode != MainMode::Guide;
        if self.agent_nada.open && self.sounds_open {
            self.set_sounds_drawer(false);
        }
        self.agent_nada.focus =
            self.agent_nada.open || (self.doc.is_some() && self.main_mode == MainMode::Guide);
    }

    pub(super) fn close_agent_nada(&mut self, ctx: &Context) {
        self.return_to_agent_chat();
        self.agent_nada.open = false;
        self.agent_nada.focus = false;
        self.agent_nada.close_masters();
        ctx.memory_mut(|m| m.surrender_focus(Id::unique(INPUT_ID)));
    }

    pub(super) fn toggle_agent_nada(&mut self, ctx: &Context) {
        if self.agent_drawer_visible() {
            self.close_agent_nada(ctx);
        } else {
            self.open_agent_nada();
        }
    }

    pub(super) fn agent_shortcut(&mut self, ctx: &Context) {
        if !self.master_picker_visible() {
            self.agent_nada.close_masters();
        }
        if self.agent_nada.masters_open
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.agent_nada.close_masters();
            ctx.memory_mut(|memory| memory.request_focus(Id::unique(INPUT_ID)));
            return;
        }
        if ctx.input_mut(|input| {
            let mut toggle = false;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key: Key::L,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                    && (modifiers.command || modifiers.ctrl)
                    && !modifiers.alt
                    && !modifiers.shift
                {
                    toggle |= !repeat;
                    false
                } else {
                    true
                }
            });
            toggle
        }) {
            self.toggle_agent_nada(ctx);
        }
    }

    pub(super) fn tutorial_example_voice(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let Some((id, _, _)) = self.tutorial_context() else {
            return;
        };
        if id.bead != nada_core::journey::JourneyId::Stem || self.is_recording_any() {
            return;
        }
        let mut project = doc.project.clone();
        let name = "voorbeeldstem".to_owned();
        if !project.tracks.contains_key(&name) {
            project.order.push(name.clone());
            project
                .tracks
                .insert(name.clone(), nada_core::journey::journey_example_voice());
            self.edit(&doc, project);
        }
        self.select(Channel::Track(name), Some(0));
        self.editor = Editor::Notes;
        self.seek(4.75);
        self.play(true);
        self.tutorial_action(StepGoal::Voice);
    }

    pub(super) fn tutorial_ask(&mut self, ctx: &Context, ask_for_proof: bool) {
        let Some((id, _, question)) = self.tutorial_context() else {
            return;
        };
        let prompt = if ask_for_proof {
            STEM_PROOF_PROMPT
        } else {
            question
        };
        self.open_agent_nada();
        self.sync_agent_provider();
        if self.agent_nada.busy() {
            return;
        }
        if self.agent_configured() {
            self.ask_agent_nada(ctx, prompt.into());
            return;
        }
        self.local_journey_reply(id, prompt, ask_for_proof);
    }

    pub(super) fn tutorial_local_proof(&mut self) {
        if let Some((key, _, _)) = self.tutorial_context() {
            self.cancel_ask();
            self.local_journey_reply(key, STEM_PROOF_PROMPT, true);
        }
    }

    fn local_journey_reply(
        &mut self,
        key: nada_core::journey::JourneyKey,
        prompt: &str,
        proof: bool,
    ) {
        let entry = self.tutorial_input_stamp();
        let can_stage = proof && self.pending_change.is_none();
        let answer = self.journey_listening_proof(key, proof);
        if can_stage {
            self.confirm_fresh_agent_proof(entry, None);
        }
        self.agent_nada
            .conversation
            .record_local_reply(prompt, &answer);
        self.agent_nada.messages.push(AgentTurn {
            prompt: prompt.into(),
            answer,
            ..Default::default()
        });
        if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
            self.save_agent_chat(&dir);
        }
    }

    fn journey_listening_proof(
        &mut self,
        key: nada_core::journey::JourneyKey,
        ask_for_proof: bool,
    ) -> String {
        use nada_core::{
            journey::JourneyId::*,
            project::{Setting, SpacePreset, parse_tuned_notes},
        };
        if self.pending_change.is_some() {
            if ask_for_proof {
                return "Bewaar het huidige voorstel of gooi het weg. Dan kan ik een nieuwe proef voor de slottoon maken.".into();
            }
            self.hear_change(true);
            return "Je huidige voorstel speelt. Wissel in PROEF even naar het origineel. Welke klank zou je bij de tweede luisterbeurt willen houden?".into();
        }
        let Some(doc) = self.doc.clone() else {
            return "Open je reis om samen te luisteren.".into();
        };
        let mut project = doc.project.clone();
        let id = key.bead;
        if id == Stem && ask_for_proof {
            let beat = match nada_core::journey::smooth_journey_voice(&mut project) {
                Ok(beat) => beat,
                Err(error) => return error,
            };
            let answer = "Ik heb scherpe medeklinkers iets teruggenomen en de pieken zachter gemaakt. Wissel tussen Voor en Na. Je opname blijft hier.";
            let summary = guide::ProefSummary {
                title: "Gladdere stem",
                text: answer.into(),
                band_deltas: None,
            };
            return match self.stage_project_proef(&doc, project, beat, None, Some(summary)) {
                Ok(()) => answer.into(),
                Err(error) => error,
            };
        }
        let track = match id {
            Aarde => "warme_bas",
            Vuur => "kala",
            Lucht => "koor",
            Licht => "kantelglas",
            Stem => {
                let Some(voice) = nada_core::journey::journey_voice_track(&project) else {
                    return "Neem eerst een stemzin op of kies de voorbeeldstem.".into();
                };
                voice
            }
            Water | Stilte => "bamboefluit",
        };
        let track = track.to_owned();
        let Some(part) = project.tracks.get_mut(&track) else {
            return "Kies een lijn die je wilt horen.".into();
        };
        let mut beat = 0.;
        let answer = match id {
            Aarde => {
                part.gain_db = (part.gain_db - 4.).max(-72.);
                "Ik zet de bas iets zachter. Hoor je nu een tweede, kleinere hartslag onder de eerste?"
            }
            Lucht => {
                part.space = Some(SpacePreset::BehindShoulder.space());
                "Het koor klinkt achter je schouder. Waar hoor je de fluit als je je ogen sluit?"
            }
            Licht => {
                if let Some(glass) = &mut part.instrument {
                    let before = glass.params.get("morph");
                    let value = if before == Some(&Setting::Number(1.)) {
                        0.
                    } else {
                        1.
                    };
                    glass.params.insert("morph".into(), Setting::Number(value));
                }
                "Hoor hoe de glasrand op een andere ster zingt. Welke kant houd je?"
            }
            Stem => {
                let Some(line) = part.clips.iter_mut().max_by(|a, b| {
                    let start = |clip: &Clip| match clip {
                        Clip::Notes(c) => c.start_beats,
                        Clip::Audio(c) => c.start_beats,
                    };
                    start(a).total_cmp(&start(b))
                }) else {
                    return "Kies een frase met een hoorbare slottoon.".into();
                };
                beat = match line {
                    Clip::Notes(line) => {
                        let Ok(mut notes) = parse_tuned_notes(&line.notes) else {
                            return "Deze frase heeft geen leesbare noten.".into();
                        };
                        let Some(last) = notes
                            .iter_mut()
                            .max_by(|a, b| a.start_beats.total_cmp(&b.start_beats))
                        else {
                            return "Kies een frase met een hoorbare slottoon.".into();
                        };
                        last.velocity *= 0.7;
                        let at = line.start_beats + (last.start_beats - 2.).max(0.);
                        line.notes = notes
                            .iter()
                            .map(|note| note.to_line())
                            .collect::<Vec<_>>()
                            .join("\n");
                        at
                    }
                    Clip::Audio(line) => {
                        let end = line.start_beats + line.length_beats;
                        line.fade_out_ms = (line.fade_out_ms + 160.)
                            .min(600_000.)
                            .min(line.length_beats * 60_000. / project.tempo_bpm * 0.5)
                            .max(line.fade_out_ms);
                        (end - 2.).max(line.start_beats)
                    }
                };
                "De slotlettergreep landt zachter. Hoeveel van de aanzet wil je in je eigen stem behouden?"
            }
            Water | Vuur | Stilte => {
                let Some(Clip::Notes(line)) = part.clips.first_mut() else {
                    return "Kies een frase met noten voor deze vergelijking.".into();
                };
                let Ok(mut notes) = parse_tuned_notes(&line.notes) else {
                    return "Deze frase heeft geen leesbare noten.".into();
                };
                let Some(last) = notes.last_mut() else {
                    return "Kies een frase met een hoorbare slottoon.".into();
                };
                let answer = match id {
                    Vuur => {
                        notes.remove(1.min(notes.len() - 1));
                        "Eén slag valt weg. Trekt de volgende aanslag je nu eerder naar de eerste tel?"
                    }
                    Water => {
                        last.length_beats *= 0.6;
                        "De fluit laat haar laatste toon eerder los. Hoor je in die ruimte de snaar doorzingen?"
                    }
                    _ => {
                        last.length_beats *= 0.5;
                        "De laatste adem eindigt eerder. Luister hoe lang de ruimte daarna nog klinkt."
                    }
                };
                beat = line.start_beats
                    + if id == Vuur {
                        0.
                    } else {
                        notes.last().map_or(0., |n| (n.start_beats - 2.).max(0.))
                    };
                line.notes = notes
                    .iter()
                    .map(|n| n.to_line())
                    .collect::<Vec<_>>()
                    .join("\n");
                answer
            }
        };
        let proof = guide::ProefSummary {
            title: "Luistervraag",
            text: answer.into(),
            band_deltas: None,
        };
        match self.stage_project_proef(&doc, project, beat, None, Some(proof)) {
            Ok(()) => answer.into(),
            Err(problem) => problem,
        }
    }

    pub(super) fn ask_agent_nada(&mut self, ctx: &Context, prompt: String) -> bool {
        self.ask_agent_nada_from(ctx, prompt, self.panic_generation)
    }

    fn ask_agent_nada_from(
        &mut self,
        ctx: &Context,
        prompt: String,
        origin_generation: u64,
    ) -> bool {
        let prompt = prompt.trim();
        if prompt.is_empty() || self.agent_nada.busy() || self.agent_idea_pending() {
            return false;
        }
        if self.doc.is_none() && self.main_mode != MainMode::Kweek && self.obsidian.story.is_empty()
        {
            self.obsidian.story = prompt.to_owned();
        }
        self.sync_agent_provider();
        let provider = self.agent_nada.provider;
        let guide_stem_busy = self.voice_mic.guide_stem_busy();
        let smoother_requested =
            self.tutorial_waiting_for_agent(self.tutorial_entry()) && requests_voice_proof(prompt);
        if !guide_stem_busy
            && smoother_requested
            && !self.agent_configured()
            && let Some((key, _, _)) = self.tutorial_context()
        {
            self.local_journey_reply(key, prompt, true);
            ctx.request_repaint();
            return true;
        }
        if self.on_start() && !self.agent_configured() {
            ctx.request_repaint();
            return true;
        }
        if guide_stem_busy || self.pending || self.queued {
            self.agent_nada.waiting_prompt = Some((prompt.to_owned(), origin_generation));
            ctx.request_repaint();
            return true;
        }
        let draft = self.pending_change.as_ref().filter(|_| self.hear_after);
        let project = match (&self.doc, draft) {
            (Some(doc), Some(change)) if doc.dir == change.dir => {
                AskProject::Refine(change.clone())
            }
            (Some(doc), _) => AskProject::Open(doc.dir.clone()),
            (None, _) => AskProject::Sketch(Box::new(self.obsidian.project())),
        };
        let proposal = draft.and_then(|change| Project::parse(&change.proposed_text).ok());
        let prior_proposal = self
            .pending_change
            .as_ref()
            .map(|change| change.proposed_text.clone());
        let studio = self.agent_studio_context(proposal.as_ref());
        let cancel = Arc::new(AtomicBool::new(false));
        let request = cloud::Request {
            project,
            conversation: self.agent_nada.conversation.clone(),
            prompt: prompt.to_owned(),
            model: self.prefs.model.clone(),
            effort: self.prefs.effort.clone(),
            fake_endpoint: self.fake_agent_endpoint(),
            direction: Direction {
                provider,
                boldness: self.agent_nada.boldness,
                studio,
                preview_only: true,
            },
            cancel: cancel.clone(),
        };
        let rx = self.start_agent_worker(ctx, request);
        self.agent_nada.messages.push(AgentTurn {
            prompt: prompt.to_owned(),
            ..Default::default()
        });
        self.agent_nada.job = Some(AgentJob {
            lesson: self.tutorial_input_stamp(),
            rx,
            cancel,
            provider,
            started_at: Instant::now(),
            phase: AgentPhase::Reading,
            from_sketch: self.doc.is_none(),
            base: self.doc.clone(),
            manual_selection: false,
            live_off: origin_generation != self.panic_generation,
            original_track: self.track.clone(),
            original_clip: self.clip,
            original_clips: self.clips_selected.clone(),
            original_section: self.section.clone(),
            prior_proposal,
            panic_generation: origin_generation,
        });
        ctx.request_repaint();
        true
    }

    fn start_agent_worker(&self, ctx: &Context, request: cloud::Request) -> Receiver<cloud::Reply> {
        #[cfg(test)]
        if let Some(worker) = &self.agent_nada.mock_worker {
            let (send, recv) = std::sync::mpsc::channel();
            worker.send((request, send)).unwrap();
            return recv;
        }
        cloud::ask(ctx.clone(), request)
    }

    fn agent_studio_context(&self, proposal: Option<&Project>) -> StudioContext {
        let mut context = self
            .doc
            .as_ref()
            .map_or_else(StudioContext::default, |doc| {
                self.studio_project_context(proposal.unwrap_or(&doc.project))
            });
        let surface = if self.stillness {
            "Stillness"
        } else if self.main_mode == MainMode::Kweek {
            context.kweek_ground = Some(self.kweek.ground_label().into());
            "Kweek"
        } else if self.doc.is_none() {
            "Start"
        } else if self.main_mode == MainMode::Guide {
            "Guide"
        } else {
            "Studio"
        };
        context.surface = Some(surface.into());
        context.active_masters = self.agent_nada.active_masters.clone();
        context.klankreis = self.agent_nada.klankreis;
        context.tanpura_active |=
            self.grondtoon_active() || self.audition.is(&AuditionOwner::StartBed);
        if self.doc.is_none() {
            let seed = self.start_seed_project();
            context.tuning = seed.tuning;
            context.raga = seed.raga;
            context.ascent = seed.ascent;
            context.unsaved_sketch = true;
            context.plan = self.obsidian.plan.clone();
            context.story = nonempty(self.obsidian.story.trim()).map(str::to_owned);
        }
        if let Some(info) = self
            .agent_nada
            .pinned_info
            .as_ref()
            .or(self.hover_info.as_ref())
            .or(self.last_hover_info.as_ref())
        {
            context.hovered_title = Some(info.title.clone());
            context.hovered_body = Some(info.body.clone());
        }
        context
    }

    pub(super) fn mark_manual_selection(&mut self) {
        if let Some(job) = &mut self.agent_nada.job {
            job.manual_selection = true;
        }
    }

    pub(super) fn live_agent_preview_failed(
        &mut self,
        current: &Arc<nada_core::live::ProposalToken>,
    ) {
        if !self
            .live_agent_draft
            .as_ref()
            .is_some_and(|live| Arc::ptr_eq(current, &live.current))
        {
            return;
        }
        self.stop_streaming_agent_layers();
        self.notice("Deze laag kon niet klinken. Agent Nada bouwt verder.");
    }

    fn stop_streaming_agent_layers(&mut self) {
        self.take_live_draft();
        if let Some(mut job) = self.agent_nada.job.take() {
            job.live_off = true;
            self.rollback_live_draft(&job);
            self.agent_nada.job = Some(job);
        }
    }

    pub(super) fn drop_live_preview_for_load(&mut self) {
        // A reset already installed the new project's engine on the worker.
        if self.take_live_draft().is_some() {
            self.cancel_ask();
        }
    }

    fn take_live_draft(&mut self) -> Option<Arc<Document>> {
        let live = self.live_agent_draft.take()?;
        live.current.revoke();
        self.clear_canvas_gestures();
        Some(live.doc)
    }

    fn rollback_live_draft(&mut self, job: &AgentJob) {
        self.live_glow.clear();
        let restored = self.studio_document();
        let selection_exists = restored.as_ref().is_some_and(|doc| {
            self.track.as_ref().is_some_and(|track| {
                track.track(&doc.project).is_some() || track.bus(&doc.project).is_some()
            })
        });
        if !job.manual_selection || !selection_exists {
            self.track.clone_from(&job.original_track);
            self.clip = job.original_clip;
            self.clips_selected.clone_from(&job.original_clips);
            self.section.clone_from(&job.original_section);
            self.piano.change_clip();
        } else if let Some(doc) = restored {
            let exists = |name: &str, index: usize| {
                doc.project
                    .tracks
                    .get(name)
                    .is_some_and(|t| index < t.clips.len())
            };
            self.clips_selected.retain(|(name, i)| exists(name, *i));
            if let (Some(track), Some(index)) = (&self.track, self.clip)
                && !exists(track.name(), index)
            {
                self.clip = None;
                self.piano.change_clip();
            }
        }
        self.send_selected_track();
        self.restore_heard_project();
    }

    fn show_agent_layer(&mut self, ctx: &Context, proposed_text: String) {
        let (Some(base), Ok(project)) = (self.doc.clone(), Project::parse(&proposed_text)) else {
            return;
        };
        let Some(previous) = self.studio_document() else {
            return;
        };
        let changed = live_glow::diff_projects(&previous.project, &project);
        let follow = self.main_mode == MainMode::Studio
            && self
                .agent_nada
                .job
                .as_ref()
                .is_some_and(|job| !job.manual_selection);
        let selection = if follow {
            let recent = project
                .order
                .iter()
                .rev()
                .find(|name| !previous.project.tracks.contains_key(*name))
                .or_else(|| {
                    project.order.iter().rev().find(|name| {
                        changed.contains(&live_glow::GlowTarget::Track((*name).clone()))
                    })
                });
            recent.map(|name| {
                let clips = &project.tracks[name].clips;
                let clip = clips
                    .iter()
                    .enumerate()
                    .rfind(|(i, _)| {
                        changed.contains(&live_glow::GlowTarget::Clip(name.clone(), *i))
                    })
                    .map(|(i, _)| i)
                    .or_else(|| (!clips.is_empty()).then_some(0));
                (Channel::Track(name.clone()), clip)
            })
        } else {
            None
        };
        self.live_glow.ignite(changed);
        if self.take_live_draft().is_none() {
            self.clear_canvas_gestures();
            // The empty composer otherwise consumes Space after submitting with Enter.
            if self.main_mode == MainMode::Studio && self.agent_nada.input.is_empty() {
                ctx.memory_mut(|m| m.surrender_focus(Id::unique(INPUT_ID)));
            }
        }
        self.invalidate_proposal_graph();
        let doc = Arc::new(base.with_committed(proposed_text, project));
        let current = Arc::new(nada_core::live::ProposalToken::default());
        self.send(Command::LiveAgentPreview {
            base,
            doc: doc.clone(),
            current: current.clone(),
        });
        self.live_agent_draft = Some(LiveAgentDraft { doc, current });
        if let Some((track, clip)) = selection {
            self.set_selection(track, clip);
        }
    }

    pub(super) fn return_waiting_prompt_to_composer(&mut self) -> bool {
        let Some((mut prompt, _)) = self.agent_nada.waiting_prompt.take() else {
            return false;
        };
        if !self.agent_nada.input.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&self.agent_nada.input);
        }
        self.agent_nada.input = prompt;
        true
    }

    pub(super) fn poll_agent_nada(&mut self, ctx: &Context) {
        if !self.pending
            && !self.queued
            && !self.voice_mic.guide_stem_busy()
            && !self.agent_idea_pending()
            && let Some((prompt, generation)) = self.agent_nada.waiting_prompt.take()
        {
            self.ask_agent_nada_from(ctx, prompt, generation);
        }
        while let Some(job) = self.agent_nada.job.as_mut() {
            let stale = job.base.as_ref().map(|base| &base.dir)
                != self.doc.as_ref().map(|doc| &doc.dir)
                || self
                    .pending_change
                    .as_ref()
                    .map(|change| &change.proposed_text)
                    != job.prior_proposal.as_ref();
            let base_edited = !stale
                && job
                    .base
                    .as_ref()
                    .zip(self.doc.as_ref())
                    .is_some_and(|(base, doc)| {
                        !Arc::ptr_eq(doc, base)
                            && (base.text != doc.text || base.project != doc.project)
                    });
            if (stale || base_edited) && self.live_agent_draft.is_some() {
                self.stop_streaming_agent_layers();
                continue;
            }
            let reply = match job.rx.try_recv() {
                Ok(reply) => reply,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    cloud::Reply::Done(Err("De verbinding werd verbroken.".into()))
                }
            };
            match reply {
                cloud::Reply::Stream(update) => {
                    let Some(turn) = self.agent_nada.messages.last_mut() else {
                        continue;
                    };
                    match update {
                        nada_agent::Update::LiveDraft {
                            proposed_text,
                            summary,
                        } => {
                            turn.record_step(summary, true);
                            if !job.from_sketch
                                && !job.live_off
                                && !stale
                                && !base_edited
                                && !self.pending
                                && !self.is_recording_any()
                            {
                                self.show_agent_layer(ctx, proposed_text);
                                // Let the canvas paint this layer even when several tools and
                                // the final reply arrived together in one provider response.
                                ctx.request_repaint();
                                break;
                            }
                        }
                        nada_agent::Update::Thinking(text) => {
                            job.phase = AgentPhase::Thinking;
                            turn.thinking.push_str(&text);
                        }
                        nada_agent::Update::Event(event) => match event {
                            nada_agent::Event::Text(text) => {
                                if !matches!(job.phase, AgentPhase::Applying) {
                                    job.phase = AgentPhase::Thinking;
                                }
                                turn.answer.push_str(&text);
                            }
                            nada_agent::Event::ToolStarted(label) => {
                                job.phase = AgentPhase::Applying;
                                turn.record_step(label, false);
                            }
                            nada_agent::Event::ToolFinished(progress) => {
                                job.phase = AgentPhase::Thinking;
                                turn.record_step(progress, true);
                            }
                            nada_agent::Event::Final(text) => turn.answer = text,
                            nada_agent::Event::Usage(usage) => {
                                turn.cost = usage
                                    .cost_usd
                                    .filter(|cost| *cost > 0.0)
                                    .map(|cost| format!("US$ {cost:.6}"));
                            }
                        },
                    }
                }
                cloud::Reply::Done(reply) => {
                    let entry = job.lesson;
                    let from_sketch = job.from_sketch;
                    let panic_generation = job.panic_generation;
                    let origin = StudioActionOrigin {
                        panic_generation,
                        lesson: entry,
                        agent: true,
                        preserve_selection: job.manual_selection,
                    };
                    let job = self.agent_nada.job.take().unwrap();
                    let live = self.take_live_draft();
                    let finish_with_preview = !stale && reply.is_ok();
                    if live.is_some() && !finish_with_preview {
                        self.rollback_live_draft(&job);
                    }
                    let previous_proof = self
                        .pending_change
                        .as_ref()
                        .filter(|_| self.tutorial_waiting_for_agent(entry))
                        .map(|change| change.proposed_text.clone());
                    match reply {
                        Ok(completed) => {
                            let (conversation, mut outcome) = completed.take();
                            let proposal = if from_sketch && !stale {
                                outcome.pending.take().and_then(|draft| {
                                    // The agent validated the draft before the temporary
                                    // sketch directory was removed. Only the project travels.
                                    let original = Project::parse(&draft.original_text);
                                    let project = Project::parse(&draft.proposed_text);
                                    draft.discard();
                                    match project {
                                        Ok(project) => {
                                            if let Some(plan) = project.plan.as_ref()
                                                && original.as_ref().is_ok_and(|original| {
                                                    original.plan.as_ref() != Some(plan)
                                                })
                                            {
                                                self.set_start_plan(plan);
                                                let mut plan_only = original.clone().unwrap();
                                                install_guide_plan(&mut plan_only, plan);
                                                if project == plan_only {
                                                    return None;
                                                }
                                            }
                                            Some(Box::new(project))
                                        }
                                        Err(error) => {
                                            self.error(format!(
                                                "Voorstel kan niet worden geopend. {error}"
                                            ));
                                            None
                                        }
                                    }
                                })
                            } else {
                                None
                            };
                            self.agent_nada.conversation = conversation;
                            if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
                                self.save_agent_chat(&dir);
                            }
                            if stale {
                                if let Some(change) = outcome.pending.take() {
                                    change.discard();
                                }
                                outcome.studio_actions.clear();
                            }
                            let has_proposal = outcome.pending.is_some();
                            if live.is_some() && !stale {
                                if !has_proposal {
                                    self.rollback_live_draft(&job);
                                } else if panic_generation != self.panic_generation {
                                    // Space paused the live layer with its draft still selected.
                                    self.hear_after = true;
                                }
                            }
                            self.finish_agent_outcome(ctx, outcome, origin);
                            if let Some(previous) = &live
                                && !stale
                                && has_proposal
                            {
                                if self.pending_change.is_some()
                                    && self.hear_after
                                    && let Some(next) = self.studio_document()
                                {
                                    self.live_glow.ignite(live_glow::diff_projects(
                                        &previous.project,
                                        &next.project,
                                    ));
                                } else {
                                    self.rollback_live_draft(&job);
                                }
                            }
                            if stale && let Some(turn) = self.agent_nada.messages.last_mut() {
                                turn.result = "Het voorstel is intussen gewijzigd.".into();
                            }
                            if let Some(turn) = self.agent_nada.messages.last_mut() {
                                turn.start_proposal = proposal;
                            }
                        }
                        Err(error) => {
                            if let Some(prompt) = self
                                .agent_nada
                                .messages
                                .last()
                                .map(|turn| turn.prompt.clone())
                            {
                                let ask_for_proof = self.tutorial_waiting_for_agent(entry)
                                    && requests_voice_proof(&prompt);
                                let lesson = self.tutorial_context().filter(|(_, _, q)| {
                                    *q == prompt
                                        || (ask_for_proof && self.tutorial_waiting_for_agent(entry))
                                });
                                let local = if live.is_some() {
                                    None
                                } else if let Some((id, _, _)) = lesson.filter(|_| {
                                    self.tutorial_entry() == entry
                                        && !stale
                                        && panic_generation == self.panic_generation
                                }) {
                                    let answer = self.journey_listening_proof(id, ask_for_proof);
                                    Some(answer)
                                } else {
                                    (!from_sketch && !stale)
                                        .then(|| {
                                            self.apply_offline_studio_fallback(
                                                ctx, &prompt, &error, origin,
                                            )
                                        })
                                        .flatten()
                                };
                                if let Some(answer) = &local {
                                    self.agent_nada
                                        .conversation
                                        .record_local_reply(&prompt, answer);
                                    if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone())
                                    {
                                        self.save_agent_chat(&dir);
                                    }
                                }
                                if let Some(turn) = self.agent_nada.messages.last_mut() {
                                    turn.error = Some(error);
                                    if let Some(local) = local {
                                        turn.answer = local;
                                        turn.result = "Bediening lokaal aangepast".into();
                                    }
                                }
                            }
                        }
                    }
                    self.confirm_fresh_agent_proof(entry, previous_proof.as_deref());
                }
            }
        }
    }

    pub(super) fn agent_drawer(&mut self, ui: &mut Ui) {
        if !self.agent_drawer_visible() {
            return;
        }
        Panel::right("agent_nada_drawer")
            .resizable(true)
            .min_size(280.)
            .max_size(520.)
            .default_size(336.)
            .frame(frame(PANEL, 12, 10).stroke(Stroke::new(1., LINE)))
            .show(ui, |ui| {
                paint_brushed_surface(ui, ui.max_rect(), 0., 0.72, false);
                self.agent_contents(ui);
            });
    }

    pub(super) fn agent_drawer_visible(&self) -> bool {
        self.agent_nada.open && (self.on_start() || self.main_mode != MainMode::Guide)
    }

    pub(super) fn guide_composer_compact(&self, ui: &Ui) -> bool {
        let input = &self.agent_nada.input;
        if self.agent_nada.chat_draft.is_some() || input.contains('\n') {
            return false;
        }
        let font = egui::TextStyle::Body.resolve(ui.style());
        let width = ui.fonts_mut(|fonts| fonts.layout_no_wrap(input.clone(), font, BONE).size().x);
        // Keep room for the mic, send or stop, and style controls in the compact row.
        let controls = if self.agent_nada.busy() { 865. } else { 700. };
        width < ui.available_width() - controls
    }

    pub(super) fn guide_agent_composer(&mut self, ui: &mut Ui, compact: bool) {
        self.agent_composer(ui, true, compact);
    }

    fn klankreis_key(&mut self, ui: &mut Ui) {
        if gold_switch(ui, "Klankreis", self.agent_nada.klankreis)
            .on_hover_text(
                "Vraag om een grondtoon, reine samenklank of een reis van stilte naar volle klank.",
            )
            .clicked()
        {
            self.agent_nada.klankreis = !self.agent_nada.klankreis;
        }
    }

    pub(super) fn suggest_guide_prompt(&mut self, prompt: &str) {
        self.open_agent_nada();
        self.agent_nada.input = prompt.to_owned();
    }

    pub(super) fn guide_agent_turns(&mut self, ui: &mut Ui, reveal_last: bool) {
        let busy = self.agent_nada.busy();
        let last = self.agent_nada.messages.len().saturating_sub(1);
        let mut prompt = None;
        let mut action = None;
        let mut listen = None;
        let mut settings = false;
        let column = ui.available_width().min(740.);
        for (index, turn) in self.agent_nada.messages.iter().enumerate() {
            let streaming = busy && index == last;
            let font = egui::TextStyle::Body.resolve(ui.style());
            let prompt_width = ui.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(turn.prompt.clone(), font, BONE)
                    .size()
                    .x
            });
            let bubble = (prompt_width + 23.)
                .max(if turn.voice.is_some() { 145. } else { 0. })
                .min(column.min(640.));
            ui.horizontal(|ui| {
                ui.add_space((column - bubble - ui.spacing().item_spacing.x).max(0.));
                let card = cockpit_frame(false).fill(RAISED).show(ui, |ui| {
                    ui.set_width((bubble - 22.).max(1.));
                    ui.label(RichText::new(&turn.prompt).color(BONE));
                    if let Some(voice) = &turn.voice {
                        let playing = self.audition.is(&AuditionOwner::AgentVoice(index));
                        let caption = if playing { "Stop idee" } else { "Hoor je idee" };
                        if cockpit_led_button(ui, caption, playing, GOLD).clicked() {
                            listen = Some((index, voice.frames.clone(), playing));
                        }
                    }
                });
                paint_brushed_surface(ui, card.response.rect, 8., 0.54, false);
            });
            if turn.voice.is_some() && turn.answer.is_empty() && !streaming {
                ui.add_space(10.);
                continue;
            }
            ui.add_space(6.);
            let card = cockpit_frame(false).fill(INK).show(ui, |ui| {
                ui.set_width((column - 22.).max(1.));
                if streaming {
                    theme::paint_resonance_portal(ui, turn.answer.len() + turn.thinking.len());
                } else {
                    ui.label(small("Agent Nada").color(MUTED));
                }
                let parsed =
                    parse_reply_tags(if streaming || turn.stopped || turn.error.is_some() {
                        complete_stream_text(&turn.answer)
                    } else {
                        &turn.answer
                    });
                if !parsed.text.is_empty() {
                    ui.label(RichText::new(display_nl::plain_text(&parsed.text)).color(BONE));
                }
                if !streaming && (!parsed.options.is_empty() || !parsed.actions.is_empty()) {
                    let usable = !busy && turn.error.is_none() && !turn.stopped;
                    ui.horizontal_wrapped(|ui| {
                        for option in parsed.options {
                            if ui
                                .add_enabled(usable, chip(&display_nl::plain_text(&option.label)))
                                .on_hover_text(display_nl::plain_text(&option.prompt))
                                .clicked()
                            {
                                prompt = Some(option.prompt);
                            }
                        }
                        for proposal in parsed.actions {
                            if ui
                                .add_enabled(usable, chip(&display_nl::plain_text(&proposal.label)))
                                .clicked()
                            {
                                action = Some(proposal.action);
                            }
                        }
                    });
                }
                if !streaming && let Some(error) = &turn.error {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(small(error_label(error)).color(GOLD))
                            .on_hover_text(display_nl::plain_text(error));
                        settings |= ui.keycap("Instellingen openen").clicked();
                    });
                }
                if !streaming && turn.stopped {
                    ui.label(small("Verzoek gestopt"));
                } else if !streaming && !turn.result.is_empty() {
                    ui.label(small(display_nl::plain_text(&turn.result)).color(GOLD));
                }
            });
            paint_brushed_surface(ui, card.response.rect, 8., 0.65, false);
            if reveal_last && index == last {
                card.response.scroll_to_me(Some(egui::Align::BOTTOM));
            }
            ui.add_space(9.);
        }
        if let Some((index, frames, playing)) = listen {
            let owner = AuditionOwner::AgentVoice(index);
            if playing {
                self.release_audition(&owner);
            } else if !self.voice_mic.busy() {
                if self.running {
                    self.set_transport(false);
                }
                self.audition_oneshot(owner, frames);
            }
        }
        let ctx = ui.ctx().clone();
        if let Some(prompt) = prompt {
            self.ask_agent_nada(&ctx, prompt);
        }
        if let Some(action) = action {
            self.run_agent_choice(&ctx, action);
        }
        if settings {
            self.open_settings();
        }
    }

    fn agent_contents(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing = vec2(7., 7.);
        ui.horizontal(|ui| {
            ui.label(strong("(·) Agent Nada", 15.).color(BONE));
            Frame::new()
                .fill(RAISED)
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(7, 2))
                .show(ui, |ui| {
                    ui.label(small(self.agent_nada.provider_label()).color(MUTED))
                        .on_hover_text("De aanbieder achter dit gesprek. Kies een andere aanbieder in Instellingen.");
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.keycap("×").on_hover_text("Agent Nada sluiten").clicked() {
                    self.close_agent_nada(&ctx);
                }
                if ui.keycap("Nieuw").on_hover_text("Nieuw gesprek").clicked() {
                    self.new_chat();
                }
            });
        });
        if self.main_mode != MainMode::Guide || self.doc.is_none() {
            self.preview_bar(ui);
        }
        ui.separator();
        Panel::bottom("agent_nada_composer")
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .exact_size(
                if self.agent_nada.chat_draft.is_some() {
                    210.
                } else {
                    194.
                } + if self.agent_nada.active_masters.is_empty() {
                    0.
                } else {
                    54.
                },
            )
            .show(ui, |ui| self.agent_composer(ui, false, false));
        let busy = self.agent_nada.busy();
        let mut send = None;
        let mut run = None;
        let mut settings = false;
        let mut switch_mode = None;
        let mut open_songkits = false;
        let mut open_proposal = None;
        let mut listen = None;
        ScrollArea::vertical()
            .id_salt(self.agent_nada.conversation.session_id())
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.agent_nada.messages.is_empty() {
                    ui.add_space(6.);
                    ui.label(
                        RichText::new("Vraag iets over het scherm of zeg hoe je stuk mag klinken.")
                            .color(MUTED),
                    );
                    ui.add_space(6.);
                    let in_kweek = self.main_mode == MainMode::Kweek;
                    let starters: &[(&str, &str)] = if in_kweek {
                        &[
                            (
                                "Hoe kruis ik twee lijnen?",
                                "Hoe kruis ik twee lijnen in Kweek?",
                            ),
                            ("Geef een ritme-idee", "Geef me een ritme-idee voor Kweek."),
                        ]
                    } else {
                        &[
                            (
                                "Drie richtingen",
                                "Luister naar dit stuk en geef drie concrete richtingen voor de volgende stap.",
                            ),
                            (
                                "Breek herhaling open",
                                "Hoe kan ik dit stuk levendiger maken zodat het niet op de automatische piloot gaat?",
                            ),
                        ]
                    };
                    ui.horizontal_wrapped(|ui| {
                        for &(chip_label, prompt) in starters {
                            if ui
                                .add_enabled(!busy, chip(chip_label))
                                .on_hover_text(prompt)
                                .clicked()
                            {
                                send = Some(prompt.to_owned());
                            }
                        }
                        let navigation = match (in_kweek, self.doc.is_none()) {
                            (true, true) => Some(("Naar Start", Some(MainMode::Studio))),
                            (_, false) => Some(("Open Zielen", None)),
                            (false, true) => None,
                        };
                        if let Some((label, mode)) = navigation
                            && ui.add(chip(label)).clicked()
                        {
                            switch_mode = mode;
                            open_songkits = mode.is_none();
                        }
                    });
                    ui.add_space(8.);
                }
                let last = self.agent_nada.messages.len().saturating_sub(1);
                for (index, turn) in self.agent_nada.messages.iter().enumerate() {
                    let streaming = busy && index == last;
                    ui.label(label("JIJ"));
                    ui.label(RichText::new(&turn.prompt).color(BONE));
                    if let Some(voice) = &turn.voice {
                        let playing = self.audition.is(&AuditionOwner::AgentVoice(index));
                        if cockpit_led_button(ui, if playing { "Stop" } else { "Hoor je idee" }, playing, GOLD).clicked() {
                            listen = Some((index, voice.frames.clone(), playing));
                        }
                    }
                    if !turn.thinking.is_empty() {
                        if streaming {
                            ui.label(small(display_nl::plain_text(&turn.thinking)));
                        } else {
                            egui::CollapsingHeader::new(small("Gedachten"))
                                .id_salt(index)
                                .show(ui, |ui| {
                                    ui.label(small(display_nl::plain_text(&turn.thinking)));
                                });
                        }
                    }
                    if streaming {
                        if self.live_agent_draft.is_some() {
                            ui.label(strong("Agent Nada bouwt live mee…", 13.).color(GOLD));
                        }
                        turn.draw_steps(ui, self.prefs.reduced_motion);
                    }
                    let parsed =
                        parse_reply_tags(if streaming || turn.stopped || turn.error.is_some() {
                            complete_stream_text(&turn.answer)
                        } else {
                            &turn.answer
                        });
                    if !parsed.text.is_empty() {
                        ui.label(RichText::new(display_nl::plain_text(&parsed.text)).color(BONE));
                    }
                    let usable = !busy && turn.error.is_none() && !turn.stopped;
                    if self.doc.is_none()
                        && let Some(project) = &turn.start_proposal
                        && ui.add_enabled(
                            usable && self.can_launch_story(),
                            chip("Open dit voorstel als nieuw stuk →"),
                        ).clicked()
                    {
                        open_proposal = Some(project.clone());
                    }
                    if !parsed.options.is_empty() || !parsed.actions.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for option in parsed.options {
                                if ui
                                    .add_enabled(usable, chip(&display_nl::plain_text(&option.label)))
                                    .on_hover_text(display_nl::plain_text(&option.prompt))
                                    .clicked()
                                {
                                    send = Some(option.prompt);
                                }
                            }
                            for proposal in parsed.actions {
                                if ui.add_enabled(usable, chip(&display_nl::plain_text(&proposal.label))).clicked() {
                                    run = Some(proposal.action);
                                }
                            }
                        });
                    }
                    if let Some(error) = &turn.error {
                        Frame::new()
                            .fill(RAISED)
                            .stroke(Stroke::new(1., GOLD))
                            .corner_radius(5)
                            .inner_margin(8)
                            .show(ui, |ui| {
                                ui.label(RichText::new(error_label(error)).color(GOLD))
                                    .on_hover_text(display_nl::plain_text(error));
                                settings |= ui.link("Instellingen openen").clicked();
                            });
                    }
                    if turn.stopped {
                        ui.label(small("Verzoek gestopt"));
                    } else if !turn.result.is_empty() {
                        ui.label(small(display_nl::plain_text(&turn.result)));
                    }
                    if let Some(cost) = &turn.cost {
                        ui.label(small(cost));
                    }
                    ui.separator();
                }
            });
        if let Some((index, frames, playing)) = listen {
            let owner = AuditionOwner::AgentVoice(index);
            if playing {
                self.release_audition(&owner);
            } else if !self.voice_mic.busy() {
                self.audition_oneshot(owner, frames);
            }
        }
        if let Some(prompt) = send {
            self.ask_agent_nada(&ctx, prompt);
        }
        if let Some(action) = run {
            self.run_agent_choice(&ctx, action);
        }
        if let Some(mode) = switch_mode {
            self.switch_main_mode(mode);
        }
        if open_songkits {
            self.open_songkits();
        }
        if let Some(mut project) = open_proposal {
            if project.plan.is_none() {
                project.plan.clone_from(&self.obsidian.plan);
            }
            self.launch_story(project, LaunchMode::StoryGuide, None);
        }
        if settings {
            self.open_settings();
        }
    }

    pub(super) fn agent_configured(&self) -> bool {
        #[cfg(test)]
        if self.agent_nada.force_offline {
            return false;
        }
        #[cfg(test)]
        if self.agent_nada.mock_worker.is_some() {
            return true;
        }
        self.agent_nada.configured
    }

    pub(super) fn add_spoken_agent_idea(&mut self, frames: Arc<[nada_core::Frame]>) {
        let after_turn = self.agent_nada.conversation.visible_turns().len();
        let serial = self
            .agent_nada
            .messages
            .iter()
            .filter_map(|turn| turn.voice.as_ref())
            .map(|voice| voice.serial)
            .max()
            .map_or(0, |serial| serial + 1);
        self.agent_nada.messages.push(AgentTurn {
            prompt: "Gesproken idee".into(),
            voice: Some(SpokenIdea {
                after_turn,
                serial,
                saved: false,
                frames,
            }),
            ..Default::default()
        });
        self.notice("Je gesproken idee staat bij Agent Nada.");
        if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
            self.save_agent_chat(&dir);
        }
    }

    pub(super) fn run_agent_choice(&mut self, ctx: &Context, action: nada_agent::StudioAction) {
        let reply = action.sound.as_ref().and_then(|sound| sound.reply.clone());
        let origin = StudioActionOrigin {
            agent: true,
            ..self.studio_action_origin()
        };
        self.apply_studio_actions_with_origin(ctx, &[action], None, false, origin);
        if let Some(reply) = reply {
            self.ask_agent_nada(ctx, reply);
        }
    }

    fn agent_composer(&mut self, ui: &mut Ui, guide: bool, compact: bool) {
        let ctx = ui.ctx().clone();
        let studio = self.agent_studio_context(None);
        let track_label = studio
            .selected_track
            .as_deref()
            .map(display_nl::human_label);
        let detail = {
            studio
                .hovered_title
                .as_deref()
                .filter(|_| self.agent_nada.pinned_info.is_some())
                .or(studio.kweek_ground.as_deref())
                .or(studio.guide_step.as_deref().filter(|_| studio.guided_mode))
                .or(track_label.as_deref())
                .or(studio.hovered_title.as_deref())
        };
        let surface = studio.surface.as_deref().unwrap_or("Studio");
        let context = detail.map_or_else(
            || surface.to_owned(),
            |detail| format!("{surface} · {detail}"),
        );
        if !guide {
            ui.spacing_mut().item_spacing.y = 4.;
            ui.separator();
            ui.horizontal(|ui| {
                Frame::new()
                    .fill(RAISED)
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        let width = ui.available_width()
                            - if self.agent_nada.pinned_info.is_some() {
                                24.
                            } else {
                                0.
                            };
                        ui.set_max_width(width.max(1.));
                        ui.add(egui::Label::new(small(&context)).truncate())
                            .on_hover_text(&context);
                    });
                if self.agent_nada.pinned_info.is_some()
                    && ui.small_keycap("×").on_hover_text("Losmaken").clicked()
                {
                    self.agent_nada.pinned_info = None;
                }
            });
            ui.horizontal(|ui| {
                self.master_key(ui);
                self.klankreis_key(ui);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(small("Stijl:").color(BONE));
                for (label, value, help) in [
                    (
                        "Subtiel",
                        Boldness::Subtle,
                        "Blijf dicht bij de klank die ik al heb.",
                    ),
                    (
                        "Eigen",
                        Boldness::Bold,
                        "Durf een duidelijk muzikaal contrast te kiezen.",
                    ),
                    (
                        "Vreemd",
                        Boldness::Strange,
                        "Zoek een klank of speelgebaar buiten mijn gebruikelijke keuzes.",
                    ),
                ] {
                    if ui
                        .add(
                            Keycap::selectable(
                                self.agent_nada.boldness == value,
                                small(label).color(BONE),
                            )
                            .small(),
                        )
                        .on_hover_text(help)
                        .clicked()
                    {
                        self.agent_nada.boldness = value;
                    }
                }
            });
        }
        self.master_chips(ui);
        let editing_sound = self.agent_nada.chat_draft.is_some();
        if editing_sound {
            ui.horizontal(|ui| {
                ui.label(small("Klankmaker · Beschrijving voor je takes"));
                if ui
                    .small_keycap("×")
                    .on_hover_text("Terug naar het gesprek")
                    .clicked()
                {
                    self.open_agent_nada();
                }
            });
        }
        let editing_sound = self.agent_nada.chat_draft.is_some();
        let id = Id::unique(INPUT_ID);
        if std::mem::take(&mut self.agent_nada.focus) {
            ctx.memory_mut(|memory| memory.request_focus(id));
            self.text_owned_keys = true;
        }
        let busy = self.agent_nada.busy() && !editing_sound;
        let can_send = !self.agent_idea_pending();
        let send_key = can_send
            && !busy
            && ctx.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|i| {
                let mut send = false;
                i.events.retain(|event| {
                    if let egui::Event::Key {
                        key: Key::Enter,
                        pressed: true,
                        modifiers,
                        repeat,
                        ..
                    } = event
                        && !modifiers.shift
                        && (modifiers.is_none() || modifiers.command || modifiers.ctrl)
                    {
                        send |= !repeat;
                        false
                    } else {
                        true
                    }
                });
                send
            });
        let hint = if editing_sound {
            self.sound
                .hint
                .as_deref()
                .unwrap_or("Een zachte slag op een keramieken kom…")
        } else if guide {
            "Wat hoor je al in je hoofd? Vertel over sfeer, partijen of een nummer..."
        } else {
            "Vraag Agent Nada iets of geef een opdracht…"
        }
        .to_owned();
        let has_text = !self.agent_nada.input.trim().is_empty();
        let ready = can_send && (editing_sound || has_text);
        let mut send = false;
        let mut stop = false;
        let phase = if editing_sound {
            None
        } else if self.agent_nada.waiting_prompt.is_some() && self.voice_mic.guide_stem_busy() {
            Some("Wacht op je opname…".into())
        } else {
            self.agent_nada.phase_label(guide)
        };
        let composer = cockpit_frame(false)
            .inner_margin(if compact { 4 } else { 6 })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(7., 4.);
                let mic = |studio: &mut Self, ui: &mut Ui| {
                    if !editing_sound {
                        ui.add_enabled_ui(!busy, |ui| {
                            studio.voice_mic_button(
                                ui,
                                voice_mic::VoiceTarget::Composer,
                                if guide { "Mic" } else { "" },
                                "Spreek je idee in",
                                "Neem een speelbaar idee op voor dit gesprek.",
                            )
                        });
                    }
                };
                let input = |studio: &mut Self, ui: &mut Ui, width: f32| {
                    let edit = TextEdit::multiline(&mut studio.agent_nada.input)
                        .id(id)
                        .desired_rows(if compact {
                            1
                        } else if guide {
                            3
                        } else {
                            2
                        })
                        .desired_width(width)
                        .hint_text(&hint);
                    if compact {
                        ui.add(edit);
                    } else {
                        ScrollArea::vertical()
                            .id_salt("agent_input_scroll")
                            .max_height(if guide { 59. } else { 47. })
                            .show(ui, |ui| ui.add(edit));
                    }
                };
                if guide {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), if compact { 26. } else { 59. }),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if compact {
                                self.klankreis_key(ui);
                                self.master_key(ui);
                                guide_style_controls(ui, &mut self.agent_nada.boldness);
                                ui.separator();
                            }
                            if busy {
                                stop = ui.keycap("Stop").clicked();
                            } else {
                                let key = if ready {
                                    send_keycap("Verstuur")
                                } else {
                                    Keycap::new("Verstuur")
                                };
                                send = ui.add_enabled(ready, key).clicked();
                            }
                            if compact && let Some(phase) = &phase {
                                ui.label(small(phase));
                            }
                            mic(self, ui);
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    input(self, ui, ui.available_width().max(20.));
                                },
                            );
                        },
                    );
                } else {
                    ui.horizontal_top(|ui| {
                        input(self, ui, (ui.available_width() - 64.).max(20.));
                        mic(self, ui);
                    });
                }
            });
        paint_brushed_surface(ui, composer.response.rect, 8., 0.48, false);
        if guide {
            if !compact {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    if let Some(phase) = &phase {
                        ui.label(small(phase));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.klankreis_key(ui);
                        self.master_key(ui);
                        guide_style_controls(ui, &mut self.agent_nada.boldness);
                    });
                });
            }
        } else {
            ui.horizontal(|ui| {
                if let Some(phase) = phase {
                    ui.label(RichText::new("(·)").color(SAFFRON.gamma_multiply(
                        if self.prefs.reduced_motion {
                            0.78
                        } else {
                            0.55 + 0.45 * agent_pulse(&ctx)
                        },
                    )));
                    let room = (ui.available_width() - 52.).max(1.);
                    ui.add_sized(vec2(room, 0.), egui::Label::new(small(&phase)).truncate())
                        .on_hover_text(phase);
                    stop = ui.keycap("Stop").clicked();
                } else {
                    send = ui
                        .add_enabled(
                            ready,
                            send_keycap(if editing_sound {
                                "Gebruik beschrijving"
                            } else {
                                "Stuur"
                            }),
                        )
                        .clicked();
                }
            });
        }
        if stop {
            if self.agent_nada.input.is_empty()
                && let Some((prompt, _)) = self.agent_nada.waiting_prompt.take()
            {
                self.agent_nada.input = prompt;
            }
            self.cancel_ask();
        } else if (send || send_key) && (editing_sound || !self.agent_nada.input.trim().is_empty())
        {
            let prompt = std::mem::take(&mut self.agent_nada.input);
            if editing_sound {
                self.sound.prompt = prompt.trim().to_owned();
                self.return_to_agent_chat();
                self.library_for_project_sounds();
            } else {
                self.ask_agent_nada(&ctx, prompt);
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        }
    }
}

fn guide_style_controls(ui: &mut Ui, boldness: &mut Boldness) {
    for (label, value) in [
        ("Vreemd", Boldness::Strange),
        ("Eigen", Boldness::Bold),
        ("Subtiel", Boldness::Subtle),
    ] {
        ui.select_keycap_value(boldness, value, label);
    }
    ui.label(small("Stijl:").color(BONE));
}

fn send_keycap(label: &str) -> Keycap<'_> {
    Keycap::selectable(true, strong(label, 13.).color(GOLD)).accent(GOLD)
}

fn chip(label: &str) -> Keycap<'_> {
    Keycap::new(small(label).color(BONE)).corner_radius(10)
}

fn nonempty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

fn error_label(error: &str) -> &'static str {
    let lower = error.to_ascii_lowercase();
    if lower.contains("missing api key") {
        "Agent Nada mist een API-sleutel voor deze aanbieder."
    } else if lower.contains("rejected the api key") {
        "De aanbieder weigert de API-sleutel van Agent Nada."
    } else if lower.contains("needs an executable agy") || lower.contains("could not start agy") {
        "Agent Nada kan AGY niet starten. Controleer de installatie of kies een andere aanbieder."
    } else {
        "Agent Nada kon geen antwoord afronden. Probeer het opnieuw of controleer de aanbieder."
    }
}

fn complete_stream_text(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    let mut end = text.len();
    for name in ["nada-optie", "nada-actie"] {
        let opener = format!("<{name}");
        let closer = format!("</{name}");
        if let Some(start) = lower.rfind(&opener) {
            let closed = lower[start..].match_indices(&closer).any(|(at, tag)| {
                lower[start + at + tag.len()..]
                    .trim_start()
                    .starts_with('>')
            });
            if !closed {
                end = end.min(start);
            }
        }
    }
    if let Some((before, tail)) = lower[..end].rsplit_once('<')
        && "nada-".starts_with(tail)
    {
        end = before.len();
    }
    &text[..end]
}

#[cfg(test)]
type MockTurn = (cloud::Request, std::sync::mpsc::Sender<cloud::Reply>);
#[cfg(test)]
type MockWorker = std::sync::mpsc::Sender<MockTurn>;

#[cfg(test)]
pub(super) fn mock_worker(studio: &mut Studio) -> Receiver<MockTurn> {
    let (send, recv) = std::sync::mpsc::channel();
    studio.prefs.provider = AssistantProvider::Anthropic.id().into();
    studio.agent_nada.mock_worker = Some(send);
    recv
}

#[cfg(test)]
#[path = "agent_nada_tests.rs"]
mod tests;
