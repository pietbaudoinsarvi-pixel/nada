use super::*;
use crate::{cloud::AskProject, info_view::HoverInfo};
use egui::{Frame, Id, RichText, ScrollArea, Stroke, TextEdit};
use nada_agent::{
    AssistantProvider, Boldness, Conversation, Direction, StudioContext, parse_reply_tags,
};
use std::sync::mpsc::TryRecvError;

const INPUT_ID: &str = "agent_nada_input";

#[derive(Default)]
pub(super) struct AgentTurn {
    pub(super) prompt: String,
    pub(super) answer: String,
    pub(super) result: String,
    thinking: String,
    stopped: bool,
    error: Option<String>,
    cost: Option<String>,
    start_proposal: Option<Box<Project>>,
}

#[derive(Clone, Copy)]
enum AgentPhase {
    Reading,
    Thinking,
    Applying,
}

struct AgentJob {
    rx: Receiver<cloud::Reply>,
    cancel: Arc<AtomicBool>,
    started_at: Instant,
    phase: AgentPhase,
    provider: AssistantProvider,
    from_sketch: bool,
}

pub(super) struct AgentNada {
    pub(super) open: bool,
    pub(super) focus: bool,
    pub(super) conversation: Conversation,
    pub(super) messages: Vec<AgentTurn>,
    input: String,
    pub(super) pinned_info: Option<HoverInfo>,
    pub(super) boldness: Boldness,
    job: Option<AgentJob>,
    provider: AssistantProvider,
    launch_settings: Option<(String, String)>,
    #[cfg(test)]
    mock_worker: Option<MockWorker>,
}

impl Default for AgentNada {
    fn default() -> Self {
        Self {
            open: true,
            focus: false,
            conversation: Conversation::default(),
            messages: Vec::new(),
            input: String::new(),
            pinned_info: None,
            boldness: Boldness::default(),
            job: None,
            provider: AssistantProvider::Auto,
            launch_settings: None,
            #[cfg(test)]
            mock_worker: None,
        }
    }
}

impl AgentNada {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn phase_label(&self) -> Option<String> {
        let job = self.job.as_ref()?;
        let elapsed = job.started_at.elapsed();
        let label = match job.phase {
            AgentPhase::Reading if elapsed < Duration::from_millis(350) => "Leest je stuk…",
            AgentPhase::Applying => "Past spoor aan…",
            _ if job.provider == AssistantProvider::Agy => "Agent Nada (AGY) denkt na…",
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

pub(crate) fn looks_like_agent_intent(text: &str) -> bool {
    if text.contains('?') {
        return true;
    }
    let text = text.to_lowercase();
    let words = text
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let words = format!(" {words} ");
    let question = [
        "wat is",
        "wat betekent",
        "wat doet",
        "hoe werkt",
        "leg uit",
        "waarom",
        "kan je",
        "kun je",
        "kun jij",
        "help",
        "what does",
        "how do",
        "how does",
        "what is",
    ]
    .iter()
    .any(|phrase| words.contains(&format!(" {phrase} ")));
    let command = ["graag ", "alsjeblieft ", "wil je ", "please "]
        .into_iter()
        .find_map(|prefix| words.trim_start().strip_prefix(prefix))
        .unwrap_or_else(|| words.trim_start());
    let command = command.trim_end();
    let (verb, target) = command.split_once(' ').unwrap_or((command, ""));
    let first_target = target.split_whitespace().next().unwrap_or_default();
    question
        || match verb {
            "open" => {
                matches!(
                    first_target,
                    "songkits"
                        | "kweek"
                        | "studio"
                        | "guide"
                        | "instellingen"
                        | "klankbeeld"
                        | "project"
                ) || target.starts_with("een ")
                    || target == "het project"
                    || target == "de instellingen"
            }
            "zet" | "schakel" => {
                first_target == "me" || target.ends_with(" aan") || target.ends_with(" uit")
            }
            "speel" => first_target == "af" || target.ends_with(" af"),
            "maak" | "bouw" => {
                matches!(first_target, "een" | "het" | "dit") && target.contains(' ')
            }
            "voeg" => target.ends_with(" toe"),
            "mix" | "master" => {
                let subject = ["dit ", "deze ", "het ", "de "]
                    .iter()
                    .find_map(|prefix| target.strip_prefix(prefix))
                    .unwrap_or(target);
                matches!(
                    subject.split_whitespace().next(),
                    Some(
                        "stuk"
                            | "nummer"
                            | "track"
                            | "spoor"
                            | "mix"
                            | "drums"
                            | "bas"
                            | "stem"
                            | "zang"
                    )
                ) || target == "dit"
            }
            "exporteer" | "verander" => !target.is_empty(),
            "neem" => target == "op" || target.ends_with(" op"),
            "pas" => target == "aan" || target.ends_with(" aan"),
            _ => false,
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

    pub(super) fn save_agent_chat(&mut self, dir: &std::path::Path) {
        if let Err(error) = self.agent_nada.conversation.save(dir) {
            self.error(format!("Gesprek opslaan mislukt. {error}"));
        }
    }

    pub(super) fn load_agent_chat(&mut self, dir: &std::path::Path) {
        self.cancel_ask();
        self.reset_agent_process();
        self.agent_nada.input.clear();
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
        self.warm_agent_process();
    }

    pub(super) fn new_chat(&mut self) {
        self.reset_agent_chat();
        if let Some(dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
            self.save_agent_chat(&dir);
        }
        self.warm_agent_process();
    }

    pub(super) fn reset_agent_chat(&mut self) {
        self.cancel_ask();
        self.reset_agent_process();
        self.agent_nada.messages.clear();
        self.agent_nada.conversation = Conversation::default();
        self.agent_nada.pinned_info = None;
        self.agent_nada.input.clear();
    }

    pub(super) fn cancel_ask(&mut self) {
        if let Some(job) = self.agent_nada.job.take() {
            job.cancel.store(true, Ordering::Release);
            if job.provider == AssistantProvider::Agy {
                self.reset_agent_process();
            }
            if let Some(turn) = self.agent_nada.messages.last_mut() {
                turn.stopped = true;
            }
        }
    }

    pub(super) fn open_agent_nada(&mut self) {
        self.agent_nada.open = true;
        self.agent_nada.focus = true;
    }

    fn close_agent_nada(&mut self, ctx: &Context) {
        self.agent_nada.open = false;
        self.agent_nada.focus = false;
        ctx.memory_mut(|m| m.surrender_focus(Id::unique(INPUT_ID)));
    }

    pub(super) fn toggle_agent_nada(&mut self, ctx: &Context) {
        if self.agent_nada.open {
            self.close_agent_nada(ctx);
        } else {
            self.open_agent_nada();
        }
    }

    pub(super) fn agent_shortcut(&mut self, ctx: &Context) {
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

    pub(super) fn ask_agent_nada(&mut self, ctx: &Context, prompt: String) -> bool {
        let prompt = prompt.trim();
        if prompt.is_empty() || self.agent_nada.busy() {
            return false;
        }
        if !self.agent_nada.open {
            self.open_agent_nada();
        }
        self.sync_agent_provider();
        let provider = self.agent_nada.provider;
        let studio = self.agent_studio_context();
        let project = self.doc.as_ref().map_or_else(
            || AskProject::Sketch(Box::new(self.obsidian.project())),
            |doc| AskProject::Open(doc.dir.clone()),
        );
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
            rx,
            cancel,
            provider,
            started_at: Instant::now(),
            phase: AgentPhase::Reading,
            from_sketch: self.doc.is_none(),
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

    fn agent_studio_context(&self) -> StudioContext {
        let mut context = self
            .doc
            .as_ref()
            .map_or_else(StudioContext::default, |doc| {
                self.studio_project_context(doc)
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
        if self.doc.is_none() {
            context.unsaved_sketch = true;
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

    pub(super) fn poll_agent_nada(&mut self, ctx: &Context) {
        while let Some(job) = self.agent_nada.job.as_mut() {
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
                            nada_agent::Event::ToolStarted(_) => job.phase = AgentPhase::Applying,
                            nada_agent::Event::ToolFinished(_) => job.phase = AgentPhase::Thinking,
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
                    let from_sketch = job.from_sketch;
                    self.agent_nada.job = None;
                    match reply {
                        Ok(completed) => {
                            let (conversation, mut outcome) = completed.take();
                            let proposal = if from_sketch {
                                outcome.pending.take().and_then(|draft| {
                                    // The agent validated the draft before the temporary
                                    // sketch directory was removed. Only the project travels.
                                    let project = Project::parse(&draft.proposed_text);
                                    draft.discard();
                                    match project {
                                        Ok(project) => Some(Box::new(project)),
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
                            self.finish_agent_outcome(ctx, outcome);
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
                                let local =
                                    self.apply_offline_studio_fallback(ctx, &prompt, &error);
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
                }
            }
        }
    }

    pub(super) fn agent_drawer(&mut self, ui: &mut Ui) {
        if !self.agent_nada.open {
            return;
        }
        Panel::right("agent_nada_drawer")
            .resizable(true)
            .min_size(280.)
            .max_size(520.)
            .default_size(336.)
            .frame(frame(PANEL, 12, 10))
            .show(ui, |ui| self.agent_contents(ui));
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
                    ui.label(small(self.agent_nada.provider_label()).color(SAFFRON));
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").on_hover_text("Agent Nada sluiten").clicked() {
                    self.close_agent_nada(&ctx);
                }
                if ui.button("Nieuw").on_hover_text("Nieuw gesprek").clicked() {
                    self.new_chat();
                }
            });
        });
        self.preview_bar(ui);
        ui.separator();
        Panel::bottom("agent_nada_composer")
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .exact_size(154.)
            .show(ui, |ui| self.agent_composer(ui));
        let busy = self.agent_nada.busy();
        let mut send = None;
        let mut run = None;
        let mut settings = false;
        let mut switch_mode = None;
        let mut open_songkits = false;
        let mut open_proposal = None;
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
                    } else if self.doc.is_none() {
                        &[
                            (
                                "Help mij beginnen",
                                "Help me in drie korte zinnen kiezen hoe ik vandaag het beste een eerste stuk kan beginnen.",
                            ),
                            (
                                "Geef een startidee",
                                "Geef me drie korte, verschillende muzikale startideeën om vandaag mee te beginnen.",
                            ),
                            (
                                "Wat doet elk scherm?",
                                "Leg in drie korte regels in gewoon Nederlands uit wat ik kan doen in Guide, Kweek en Studio. Geef elk scherm één regel.",
                            ),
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
                            (_, false) => Some(("Open Songkits", None)),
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
                    if !turn.thinking.is_empty() {
                        if streaming {
                            ui.label(small(&turn.thinking));
                        } else {
                            egui::CollapsingHeader::new(small("Gedachten"))
                                .id_salt(index)
                                .show(ui, |ui| {
                                    ui.label(small(&turn.thinking));
                                });
                        }
                    }
                    let parsed =
                        parse_reply_tags(if streaming || turn.stopped || turn.error.is_some() {
                            complete_stream_text(&turn.answer)
                        } else {
                            &turn.answer
                        });
                    if !parsed.text.is_empty() {
                        ui.label(RichText::new(parsed.text).color(BONE));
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
                                    .add_enabled(usable, chip(&option.label))
                                    .on_hover_text(&option.prompt)
                                    .clicked()
                                {
                                    send = Some(option.prompt);
                                }
                            }
                            for proposal in parsed.actions {
                                if ui.add_enabled(usable, chip(&proposal.label)).clicked() {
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
                                    .on_hover_text(error);
                                settings |= ui.link("Instellingen openen").clicked();
                            });
                    }
                    if turn.stopped {
                        ui.label(small("Verzoek gestopt"));
                    } else if !turn.result.is_empty() {
                        ui.label(small(&turn.result));
                    }
                    if let Some(cost) = &turn.cost {
                        ui.label(small(cost));
                    }
                    ui.separator();
                }
            });
        if let Some(prompt) = send {
            self.ask_agent_nada(&ctx, prompt);
        }
        if let Some(action) = run {
            self.apply_studio_actions_inner(&ctx, &[action], None);
        }
        if let Some(mode) = switch_mode {
            self.switch_main_mode(mode);
        }
        if open_songkits {
            self.open_songkits();
        }
        if let Some(project) = open_proposal {
            self.launch_story(project, LaunchMode::StoryGuide, None);
        }
        if settings {
            self.open_settings();
        }
    }

    fn agent_composer(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let studio = self.agent_studio_context();
        let detail = studio
            .hovered_title
            .as_deref()
            .filter(|_| self.agent_nada.pinned_info.is_some())
            .or(studio.kweek_ground.as_deref())
            .or(studio.guide_step.as_deref().filter(|_| studio.guided_mode))
            .or(studio.selected_track.as_deref())
            .or(studio.hovered_title.as_deref())
            .or_else(|| {
                (studio.surface.as_deref() == Some("Start")).then(|| self.obsidian.step_label())
            });
        let surface = studio.surface.as_deref().unwrap_or("Studio");
        let context = detail.map_or_else(
            || surface.to_owned(),
            |detail| format!("{surface} · {detail}"),
        );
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
                && ui.small_button("×").on_hover_text("Losmaken").clicked()
            {
                self.agent_nada.pinned_info = None;
            }
        });
        ui.horizontal(|ui| {
            for (label, value) in [
                ("Subtiel", Boldness::Subtle),
                ("Eigen", Boldness::Bold),
                ("Vreemd", Boldness::Strange),
            ] {
                ui.selectable_value(&mut self.agent_nada.boldness, value, label);
            }
        });
        let id = Id::unique(INPUT_ID);
        if std::mem::take(&mut self.agent_nada.focus) {
            ctx.memory_mut(|memory| memory.request_focus(id));
            self.text_owned_keys = true;
        }
        let busy = self.agent_nada.busy();
        let send_key = !busy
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
        ScrollArea::vertical()
            .id_salt("agent_input_scroll")
            .max_height(59.)
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.agent_nada.input)
                        .id(id)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Vraag Agent Nada iets of geef een opdracht…"),
                );
            });
        ui.horizontal(|ui| {
            if let Some(phase) = self.agent_nada.phase_label() {
                ui.label(
                    RichText::new("(·)")
                        .color(SAFFRON.gamma_multiply(0.55 + 0.45 * agent_pulse(&ctx))),
                );
                let room = (ui.available_width() - 52.).max(1.);
                ui.add_sized(vec2(room, 0.), egui::Label::new(small(&phase)).truncate())
                    .on_hover_text(phase);
                if ui.button("Stop").clicked() {
                    self.cancel_ask();
                }
            } else if (ui
                .add_enabled(
                    !self.agent_nada.input.trim().is_empty(),
                    egui::Button::new(strong("Stuur", 13.).color(INK)).fill(SAFFRON),
                )
                .clicked()
                || send_key)
                && !self.agent_nada.input.trim().is_empty()
            {
                let prompt = std::mem::take(&mut self.agent_nada.input);
                self.ask_agent_nada(&ctx, prompt);
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        });
    }
}

fn chip(label: &str) -> egui::Button<'_> {
    egui::Button::new(small(label).color(BONE))
        .fill(RAISED)
        .stroke(Stroke::new(1., SOFT_LINE))
        .corner_radius(10)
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
