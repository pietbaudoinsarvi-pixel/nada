//! One input take at a time, routed back to the surface that requested it.
use crate::{
    AudioCommand, Channel, Command, Document, Studio,
    audio::{NO_MIC, NO_SOUND},
    audition::AuditionOwner,
    glyphs::{self, Glyph},
    kweek::Ground,
    model,
    project_io::Capture,
};
use eframe::egui::{Key, Modifiers, Ui};
use nada_core::{
    Frame, Project, SAMPLE_RATE,
    cadence::{self, SpeechOnset},
    devices::chimera::{Archetype, DEFAULT_CORNERS},
    devices::tanpura::TanpuraTuning,
    nada_yoga::{parse_tonic_pc, render_tanpura_loop, tonic_pc_to_sa_hz},
    project::{AudioClip, Clip, Sound, TunedNote},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

pub(crate) const START_SOUND: &str = "stem-begin";
pub(crate) const GROUND_PAUSE_HINT: &str = "Pauzeer je stuk om de grondtoon te horen";

pub(crate) fn grondtoon_switch(ui: &mut Ui, active: bool, playing: bool, help: &str) -> bool {
    let switch = ui
        .add_enabled_ui(!playing, |ui| {
            crate::theme::gold_switch(ui, "Grondtoon", active)
        })
        .inner
        .on_hover_text(help)
        .on_disabled_hover_text(GROUND_PAUSE_HINT);
    switch.clicked()
        || (playing
            && switch.contains_pointer()
            && ui.input(|input| input.pointer.primary_clicked()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VoiceTarget {
    Composer,
    GuideStem,
    GuideCrafterRhythm,
    GuideCrafterMelody,
    GuideCrafterLayer,
    KweekSpecimen(Ground),
    EarHum,
    StudioTrack(String),
    StudioDrumPad(String, u8),
    Sounds,
    SongkitsVoiceDna,
    PaintCanvas,
}

pub(crate) struct ActiveVoiceCapture {
    target: VoiceTarget,
    started_at: Instant,
}

#[derive(Clone)]
struct PendingVoice {
    target: VoiceTarget,
    project: Option<PathBuf>,
    beat: f64,
    discarded: bool,
    panic_generation: u64,
}

#[derive(Default)]
pub(crate) struct VoiceMicState {
    active: Option<ActiveVoiceCapture>,
    pending_target: Option<PendingVoice>,
    processing: Option<VoiceJob>,
    ground_tone_off: bool,
    ground_loop: Option<(GroundVoice, Arc<[Frame]>)>,
}

#[derive(Clone, Copy, PartialEq)]
struct GroundVoice {
    sa_hz: f32,
    tuning: TanpuraTuning,
    jawari: f32,
}

impl GroundVoice {
    fn for_project(project: Option<&Project>, beat: f64) -> Self {
        let Some(project) = project else {
            return Self {
                sa_hz: 146.83,
                tuning: TanpuraTuning::SaPa,
                jawari: 0.62,
            };
        };
        let profile = crate::project_ascent(project).profile();
        Self {
            sa_hz: tonic_pc_to_sa_hz(parse_tonic_pc(project.key_at(beat))),
            tuning: profile.tanpura,
            jawari: profile.jawari_openness,
        }
    }
}

impl VoiceMicState {
    pub(crate) fn ground_tone(&self) -> bool {
        !self.ground_tone_off
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending_target.is_some() || self.processing.is_some()
    }

    pub(crate) fn recording_track(&self) -> Option<&str> {
        let request = self
            .pending_target
            .as_ref()
            .or_else(|| self.processing.as_ref().map(|job| &job.request))?;
        match &request.target {
            VoiceTarget::StudioTrack(track) | VoiceTarget::StudioDrumPad(track, _) => Some(track),
            _ => None,
        }
    }

    pub(crate) fn guide_stem_busy(&self) -> bool {
        self.pending_target
            .as_ref()
            .is_some_and(|request| request.target == VoiceTarget::GuideStem)
            || self
                .processing
                .as_ref()
                .is_some_and(|job| job.request.target == VoiceTarget::GuideStem)
    }
}

struct VoiceJob {
    request: PendingVoice,
    result: mpsc::Receiver<Result<ProcessedVoice, String>>,
}

struct ProcessedVoice {
    prepared: PreparedVoice,
    recovery: Option<VoiceTake>,
}

enum PreparedVoice {
    AgentIdea(Arc<[Frame]>),
    Rhythm(VoicePhrase),
    Melody(VoicePhrase),
    Ear(VoicePhrase),
    Kweek(Ground, VoicePhrase, Arc<[Frame]>),
    Asset(VoiceTake),
}

impl PreparedVoice {
    fn process(request: &PendingVoice, capture: Capture) -> Result<ProcessedVoice, String> {
        let take = VoiceTake::trim(capture).ok_or(NO_SOUND)?;
        let prepared = match request.target {
            VoiceTarget::Composer => Self::AgentIdea(take.playback()?),
            VoiceTarget::GuideCrafterRhythm => Self::Rhythm(VoicePhrase {
                rhythm: VoicePhrase::analyse_rhythm(&take.playback()?),
                ..VoicePhrase::default()
            }),
            VoiceTarget::GuideCrafterMelody => Self::Melody(VoicePhrase {
                melody: cadence::analyse_melody(&take.playback()?, 60.),
                ..VoicePhrase::default()
            }),
            VoiceTarget::EarHum => Self::Ear(VoicePhrase::analyse(&take.playback()?)),
            VoiceTarget::KweekSpecimen(ground) if request.project.is_none() => {
                let frames = take.playback()?;
                Self::Kweek(ground, VoicePhrase::analyse(&frames), frames)
            }
            _ => {
                return Ok(ProcessedVoice {
                    prepared: Self::Asset(take),
                    recovery: None,
                });
            }
        };
        let needs_recovery = matches!(
            prepared,
            Self::Rhythm(_) | Self::Melody(_) | Self::Kweek(..)
        ) || matches!(prepared, Self::AgentIdea(_))
            && request.project.is_none();
        Ok(ProcessedVoice {
            prepared,
            recovery: needs_recovery.then_some(take),
        })
    }
}

#[derive(Clone)]
pub(crate) struct VoiceTake {
    pub rate: u32,
    pub channels: u16,
    pub frames: Arc<[Frame]>,
}

impl VoiceTake {
    fn trim(capture: Capture) -> Option<Self> {
        let Capture {
            rate,
            channels,
            frames,
            ..
        } = capture;
        if rate == 0 || !(1..=2).contains(&channels) {
            return None;
        }
        let window = (rate / 200).max(1) as usize;
        let energy = |block: &[Frame]| {
            (block
                .iter()
                .map(|f| f[0].powi(2).max(f[1].powi(2)))
                .sum::<f32>()
                / block.len() as f32)
                .sqrt()
        };
        let levels: Vec<_> = frames.chunks(window).map(energy).collect();
        let peak = levels.iter().copied().reduce(f32::max)?;
        // Compare against a low percentile of the take as well as the digital noise floor.
        // Cap the threshold below the quietest useful fraction of the peak.
        let mut sorted = levels.clone();
        let at = sorted.len() / 5;
        let (_, floor, _) = sorted.select_nth_unstable_by(at, f32::total_cmp);
        let threshold = (*floor * 2.5).min(peak * 0.18).max(1e-5);
        let first = levels.iter().position(|&level| level >= threshold)?;
        let last = levels.iter().rposition(|&level| level >= threshold)?;
        let pad = rate as usize / 40;
        let start = (first * window).saturating_sub(pad);
        let end = ((last + 1) * window + pad).min(frames.len());
        Some(Self {
            rate,
            channels,
            frames: frames[start..end].into(),
        })
    }

    pub(crate) fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.rate)
    }

    fn playback(&self) -> Result<Arc<[Frame]>, String> {
        if self.rate == SAMPLE_RATE {
            Ok(self.frames.clone())
        } else {
            nada_core::resample_frames(&self.frames, self.rate, SAMPLE_RATE).map(Into::into)
        }
    }

    fn clip(&self, sound: &str, beat: f64, tempo: f64) -> AudioClip {
        AudioClip {
            start_beats: beat,
            length_beats: self.seconds() * tempo / 60.,
            sound: sound.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct VoicePhrase {
    // At 60 BPM the beat positions are seconds, so the same seed fits the chosen project tempo.
    rhythm: Vec<SpeechOnset>,
    melody: Vec<TunedNote>,
}

impl VoicePhrase {
    pub(crate) fn analyse(frames: &[Frame]) -> Self {
        Self {
            rhythm: Self::analyse_rhythm(frames),
            melody: cadence::analyse_melody(frames, 60.),
        }
    }

    fn analyse_rhythm(frames: &[Frame]) -> Vec<SpeechOnset> {
        let mut analysis = cadence::analyse_audio(frames, 60.);
        if analysis.onsets.is_empty() {
            analysis.onsets.push(SpeechOnset {
                beat: 0.,
                length_beats: analysis.total_beats,
                strength: 0.75,
                pitch_hz: None,
            });
        }
        analysis.onsets
    }

    pub(crate) fn rhythm(&self, tempo: f64) -> Vec<SpeechOnset> {
        let scale = tempo / 60.;
        self.rhythm
            .iter()
            .map(|o| SpeechOnset {
                beat: o.beat * scale,
                length_beats: o.length_beats * scale,
                ..*o
            })
            .collect()
    }

    pub(crate) fn melody(&self, tempo: f64) -> Vec<TunedNote> {
        let scale = tempo / 60.;
        self.melody
            .iter()
            .map(|n| TunedNote {
                start_beats: n.start_beats * scale,
                length_beats: n.length_beats * scale,
                ..*n
            })
            .collect()
    }

    pub(crate) fn notes(&self, tempo: f64, pitch: u8, rhythm: bool) -> Vec<TunedNote> {
        if !rhythm && !self.melody.is_empty() {
            return self.melody(tempo);
        }
        self.rhythm(tempo)
            .iter()
            .map(|o| TunedNote {
                ornament: Default::default(),
                start_beats: o.beat,
                length_beats: o.length_beats,
                pitch,
                cents: 0.,
                velocity: f64::from(o.strength).clamp(0.25, 0.95),
            })
            .collect()
    }
}

pub(crate) fn can_record_track(kind: Option<&str>) -> bool {
    matches!(
        kind,
        None | Some("sampler" | "texture" | "chimera" | "drums")
    )
}

pub(crate) fn voice_sound(name: &str) -> Sound {
    let mut sound = Sound {
        file: format!("sounds/{name}.wav"),
        ..Default::default()
    };
    sound.mark_microphone_recording();
    sound
}

impl Studio {
    pub(crate) fn voice_mic_button(
        &mut self,
        ui: &mut Ui,
        target: VoiceTarget,
        idle_label: &str,
        hover_title: &str,
        hover_body: &str,
    ) {
        let elapsed = self
            .voice_mic
            .active
            .as_ref()
            .filter(|active| active.target == target)
            .map(|active| active.started_at.elapsed().as_secs_f32());
        let enabled = elapsed.is_some()
            || (!self.obsidian.creating
                && self.live_agent_draft.is_none()
                && !self.start_requested
                && !self.voice_mic.busy()
                && self.audio_capture.is_none()
                && self.take.is_none()
                && self.voice_target_available(&target));
        let input = elapsed.map(|seconds| {
            let pulse = (1. + (seconds * std::f32::consts::TAU).sin()) * 0.5;
            let peak = self
                .position
                .input
                .map_or(0., |frame| frame[0].max(frame[1]));
            (pulse, peak.max(0.).sqrt())
        });
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                glyphs::microphone(ui, idle_label, hover_title, input)
            })
            .inner;
        if enabled && target == VoiceTarget::GuideStem {
            crate::spotlight(ui, crate::SpotlightTarget::Voice, response.rect);
        }
        self.note_hover(
            &response,
            hover_title,
            hover_body,
            Some("Klik opnieuw of druk op Esc om te stoppen."),
        );
        if !self.info_view {
            response.clone().on_hover_text(hover_body);
        }
        if response.clicked() {
            if elapsed.is_some() {
                self.finish_voice_mic();
            } else {
                self.start_voice_mic(target);
            }
        }
    }

    pub(crate) fn agent_idea_pending(&self) -> bool {
        self.voice_mic
            .pending_target
            .as_ref()
            .is_some_and(|request| request.target == VoiceTarget::Composer)
            || self
                .voice_mic
                .processing
                .as_ref()
                .is_some_and(|job| job.request.target == VoiceTarget::Composer)
    }

    pub(crate) fn clear_agent_idea_capture(&mut self) {
        if self.agent_idea_pending() {
            self.finish_voice_mic();
            if let Some(request) = &mut self.voice_mic.pending_target {
                request.discarded = true;
            }
            if let Some(job) = &mut self.voice_mic.processing {
                job.request.discarded = true;
            }
        }
    }

    fn voice_target_available(&self, target: &VoiceTarget) -> bool {
        !self.pending
            && self.closing.is_none()
            && self.capture_save.is_none()
            && (*target != VoiceTarget::GuideStem
                || (!self.agent_nada.busy() && self.pending_change.is_none()))
    }

    fn start_voice_mic(&mut self, target: VoiceTarget) {
        if self.live_agent_draft.is_some()
            || self.voice_mic.busy()
            || self.audio_capture.is_some()
            || self.take.is_some()
            || self.obsidian.creating
            || self.start_requested
            || !self.voice_target_available(&target)
        {
            return;
        }
        let beat = if self.running {
            self.position.beat
        } else {
            self.cue
        };
        let project = self.doc.as_ref().map(|doc| doc.dir.clone());
        self.cancel_start_sketch();
        self.stop_all_auditions();
        if self.running {
            self.set_transport(false);
        }
        if self
            .audio
            .send(AudioCommand::Capture(None, None, beat))
            .is_err()
        {
            self.voice_capture_failed(NO_MIC.into());
            return;
        }
        self.capture_lesson = self.tutorial_input_stamp();
        self.voice_mic.active = Some(ActiveVoiceCapture {
            target: target.clone(),
            started_at: Instant::now(),
        });
        self.voice_mic.pending_target = Some(PendingVoice {
            target,
            project,
            beat,
            discarded: false,
            panic_generation: self.panic_generation,
        });
        self.update_voice_ground();
        self.notice("Microfoon neemt op · klik opnieuw of druk op Esc");
    }

    pub(crate) fn toggle_voice_ground(&mut self) {
        self.voice_mic.ground_tone_off = !self.voice_mic.ground_tone_off;
        self.update_voice_ground();
    }

    pub(crate) fn grondtoon_active(&self) -> bool {
        !self.running && self.audition.is(&AuditionOwner::VoiceGround)
    }

    pub(crate) fn grondtoon_level(&self) -> f32 {
        if !self.grondtoon_active() {
            return 0.;
        }
        let Some((_, frames)) = &self.voice_mic.ground_loop else {
            return 0.;
        };
        let index = self.audition.started().map_or(0, |at| {
            (at.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE)) as usize % frames.len()
        });
        frames[index..]
            .iter()
            .take(360)
            .step_by(4)
            .flatten()
            .map(|sample| sample.abs())
            .fold(0., f32::max)
            * 0.5
    }

    pub(crate) fn toggle_grondtoon(&mut self) {
        if self.running {
            self.notice(GROUND_PAUSE_HINT);
            return;
        }
        if self.grondtoon_active() {
            self.release_audition(&AuditionOwner::VoiceGround);
        } else {
            self.start_grondtoon();
        }
        if self.guide_stem_recording() {
            self.voice_mic.ground_tone_off = !self.grondtoon_active();
        }
    }

    fn guide_stem_recording(&self) -> bool {
        self.voice_mic
            .active
            .as_ref()
            .is_some_and(|active| active.target == VoiceTarget::GuideStem)
    }

    fn start_grondtoon(&mut self) {
        if self.running {
            return;
        }
        let beat = self.cue;
        let voice = GroundVoice::for_project(self.doc.as_ref().map(|doc| &doc.project), beat);
        let cached = &mut self.voice_mic.ground_loop;
        if cached
            .as_ref()
            .is_none_or(|(previous, _)| *previous != voice)
        {
            *cached = Some((voice, breathing_ground(voice)));
        }
        let frames = cached.as_ref().unwrap().1.clone();
        self.audition_loop(AuditionOwner::VoiceGround, frames);
    }

    pub(crate) fn refresh_grondtoon(&mut self) {
        if self.grondtoon_active() {
            let beat = self.cue;
            let voice = GroundVoice::for_project(self.doc.as_ref().map(|doc| &doc.project), beat);
            if self
                .voice_mic
                .ground_loop
                .as_ref()
                .is_none_or(|(previous, _)| *previous != voice)
            {
                self.start_grondtoon();
            }
        }
    }

    fn update_voice_ground(&mut self) {
        if self.guide_stem_recording() && self.voice_mic.ground_tone() {
            if !self.grondtoon_active() {
                self.start_grondtoon();
            }
        } else if self.guide_stem_recording() {
            self.release_audition(&AuditionOwner::VoiceGround);
        }
    }

    pub(crate) fn finish_voice_mic(&mut self) {
        if self.voice_mic.active.take().is_some() {
            self.release_audition(&AuditionOwner::VoiceGround);
            if self.audio.send(AudioCommand::FinishCapture).is_ok() {
                self.notice("Opname wordt verwerkt…");
            } else {
                self.voice_capture_failed(NO_MIC.into());
            }
        }
    }

    pub(crate) fn voice_stop_button(&mut self, ui: &mut Ui) {
        let Some(active) = &self.voice_mic.active else {
            return;
        };
        let seconds = active.started_at.elapsed().as_secs_f32();
        let pulse = (1. + (seconds * std::f32::consts::TAU).sin()) * 0.5;
        if glyphs::button(
            ui,
            Glyph::Mic,
            &format!("● Stop opname ({}s)", seconds as u64),
            true,
            pulse,
        )
        .clicked()
        {
            self.finish_voice_mic();
        }
    }

    pub(crate) fn voice_mic_escape(&mut self, ctx: &eframe::egui::Context) {
        if self.voice_mic.active.is_some()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.panic_silence();
        }
    }

    pub(crate) fn voice_mic_tick(&mut self, ctx: &eframe::egui::Context) {
        if self.voice_mic.active.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let result = self
            .voice_mic
            .processing
            .as_ref()
            .filter(|job| !self.pending || job.request.discarded)
            .and_then(|job| match job.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("De opname kon niet worden verwerkt.".into()))
                }
            });
        if let Some(result) = result
            && let Some(job) = self.voice_mic.processing.take()
        {
            self.complete_voice_capture(job.request, result);
            ctx.request_repaint();
        }
    }

    pub(crate) fn voice_document_reset(&mut self) {
        if let Some(pending) = &mut self.voice_mic.pending_target {
            pending.discarded = true;
        }
        self.finish_voice_mic();
        if let Some(job) = &mut self.voice_mic.processing {
            job.request.discarded = true;
        }
    }

    pub(crate) fn voice_capture_failed(&mut self, message: String) {
        let voice = self.voice_mic.pending_target.take();
        self.voice_mic.active = None;
        self.release_audition(&AuditionOwner::VoiceGround);
        if voice.is_none_or(|pending| !pending.discarded) {
            self.error(message);
        }
    }

    pub(crate) fn voice_captured(&mut self, capture: Capture, ctx: &eframe::egui::Context) {
        self.voice_mic.active = None;
        self.release_audition(&AuditionOwner::VoiceGround);
        if let Some(mut request) = self
            .voice_mic
            .pending_target
            .take()
            .filter(|request| !request.discarded)
        {
            if (self.start_requested || self.project_replacement.is_some())
                && request.project.is_some()
                && matches!(
                    request.target,
                    VoiceTarget::GuideCrafterRhythm | VoiceTarget::GuideCrafterMelody
                )
            {
                request.target = VoiceTarget::Sounds;
            }
            let (send, result) = mpsc::channel();
            let ctx = ctx.clone();
            let job_request = request.clone();
            thread::spawn(move || {
                let _ = send.send(PreparedVoice::process(&job_request, capture));
                ctx.request_repaint();
            });
            self.voice_mic.processing = Some(VoiceJob { request, result });
            self.notice("Opname wordt verwerkt…");
        }
    }

    fn complete_voice_capture(
        &mut self,
        request: PendingVoice,
        result: Result<ProcessedVoice, String>,
    ) {
        if request.discarded {
            return;
        }
        if request.project.as_deref() != self.doc.as_ref().map(|doc| doc.dir.as_path()) {
            self.error("Het stuk is gewisseld tijdens de opname.");
            return;
        }
        let saved = result.and_then(|ProcessedVoice { prepared, recovery }| {
            if self.closing.is_some()
                && let Some(take) = recovery
            {
                if let Some(doc) = self.doc.clone() {
                    return self.save_voice_edit(
                        doc,
                        VoiceTarget::Sounds,
                        take,
                        request.beat,
                        request.panic_generation,
                    );
                }
                self.file
                    .send(Command::SaveVoiceRecovery(take))
                    .map_err(|e| e.to_string())?;
                self.pending = true;
                Ok(())
            } else {
                self.complete_voice_mic_take(request, prepared)
            }
        });
        if let Err(error) = saved {
            self.error(error);
        }
    }

    fn complete_voice_mic_take(
        &mut self,
        request: PendingVoice,
        take: PreparedVoice,
    ) -> Result<(), String> {
        let doc = self.doc.clone();
        let tempo = doc
            .as_ref()
            .map_or_else(|| Project::default().tempo_bpm, |doc| doc.project.tempo_bpm);
        match take {
            PreparedVoice::AgentIdea(frames) => self.add_spoken_agent_idea(frames),
            PreparedVoice::Rhythm(phrase) => {
                self.guide.crafter.spec.vocal_rhythm = phrase.rhythm(tempo);
                self.notice("Je stemritme staat klaar in de Crafter.");
            }
            PreparedVoice::Melody(phrase) => {
                let notes = phrase.melody(tempo);
                if notes.is_empty() {
                    return Err(
                        "Geen toonhoogte gevonden. Neurie een paar tonen en probeer opnieuw."
                            .into(),
                    );
                }
                self.guide.crafter.spec.vocal_melody = notes;
                self.notice("Je melodie staat klaar in de Crafter.");
            }
            PreparedVoice::Kweek(ground, phrase, frames) => {
                self.kweek.keep_voice(ground, None, phrase, Some(frames));
                self.notice("Je stem staat klaar bij Jouw lijn.");
            }
            PreparedVoice::Ear(phrase) => {
                let mut project = doc
                    .as_ref()
                    .map_or_else(Project::default, |doc| doc.project.clone());
                let pitch = crate::organism_keys::piece_pitches(&project, request.beat)[0].note;
                let notes = phrase.notes(tempo, pitch, false);
                let name = crate::ear::add_ear_track(
                    &mut project,
                    cadence::melody_clip(&notes, request.beat),
                );
                if self.keep_kweek_project(project) {
                    if doc.is_some() {
                        self.select(Channel::Track(name), Some(0));
                    }
                    self.notice("Je stem staat als speelbare noten op Ear.");
                }
            }
            PreparedVoice::Asset(take) => {
                let doc = doc.ok_or("Open een stuk om deze opname te gebruiken.")?;
                let target = if self.closing.is_some() && request.target == VoiceTarget::GuideStem {
                    VoiceTarget::Sounds
                } else {
                    request.target
                };
                self.save_voice_edit(doc, target, take, request.beat, request.panic_generation)?;
            }
        }
        Ok(())
    }

    fn save_voice_edit(
        &mut self,
        doc: Arc<Document>,
        target: VoiceTarget,
        take: VoiceTake,
        beat: f64,
        panic_generation: u64,
    ) -> Result<(), String> {
        self.file
            .send(Command::RecordVoice(
                doc,
                target,
                take,
                beat,
                panic_generation,
            ))
            .map_err(|e| e.to_string())?;
        self.pending = true;
        self.preview_at = None;
        Ok(())
    }

    pub(crate) fn voice_saved(
        &mut self,
        target: VoiceTarget,
        dir: &Path,
        name: String,
        phrase: Option<VoicePhrase>,
    ) {
        let Some(doc) = self
            .doc
            .clone()
            .filter(|doc| doc.dir == dir && doc.project.sounds.contains_key(&name))
        else {
            return;
        };
        let message = match target {
            VoiceTarget::GuideCrafterLayer => {
                self.guide.crafter.attach(name);
                "Je stem is de bron van de neurale laag."
            }
            VoiceTarget::KweekSpecimen(ground) => {
                if let Some(phrase) = phrase {
                    self.kweek.keep_voice(ground, Some(name), phrase, None);
                }
                "Je stem staat klaar bij Jouw lijn."
            }
            VoiceTarget::SongkitsVoiceDna => {
                self.songkits.own_sound_dna = Some(name);
                "Je stem klinkt mee als laag in Kruisklank."
            }
            VoiceTarget::PaintCanvas => {
                self.paint_sound(&doc, &name);
                "Je stem is opgeslagen. Het spectrogram wordt geopend."
            }
            VoiceTarget::StudioTrack(_) | VoiceTarget::StudioDrumPad(..) => {
                "Je stem staat op het spoor."
            }
            _ => "Je stem staat bij Klanken.",
        };
        self.notice(message);
    }
}

fn breathing_ground(voice: GroundVoice) -> Arc<[Frame]> {
    let mut frames = render_tanpura_loop(voice.sa_hz, voice.tuning, voice.jawari, 5.2);
    // The preview player fades the last edge of every loop. Match it on the incoming edge.
    let edge = (SAMPLE_RATE / 200) as usize;
    for (i, frame) in frames[..edge].iter_mut().enumerate() {
        let fade = i as f32 / edge as f32;
        *frame = frame.map(|sample| sample * fade);
    }
    frames.into()
}

impl VoiceTarget {
    pub(crate) fn missing_track(&self, project: &Project) -> bool {
        matches!(self, Self::StudioTrack(track) | Self::StudioDrumPad(track, _) if !project.tracks.contains_key(track))
    }

    pub(crate) fn place_take(
        &self,
        project: &mut Project,
        name: &str,
        take: &VoiceTake,
        beat: f64,
    ) -> Result<(), String> {
        match self {
            VoiceTarget::GuideStem => {
                let track = model::unique("Stemopname", |track| project.tracks.contains_key(track));
                project.order.push(track.clone());
                project.tracks.insert(
                    track,
                    nada_core::project::Track {
                        clips: vec![Clip::Audio(take.clip(name, beat, project.tempo_bpm))],
                        ..Default::default()
                    },
                );
            }
            VoiceTarget::StudioTrack(track) => bind_track(project, track, None, name, take, beat)?,
            VoiceTarget::StudioDrumPad(track, pad) => {
                bind_track(project, track, Some(*pad), name, take, beat)?
            }
            VoiceTarget::SongkitsVoiceDna => {
                cadence::add_voice_neural_drone(project, name)?;
            }
            _ => {}
        }
        project.validate()
    }
}

fn bind_track(
    project: &mut Project,
    track: &str,
    pad: Option<u8>,
    sound: &str,
    take: &VoiceTake,
    beat: f64,
) -> Result<(), String> {
    let target = project
        .tracks
        .get_mut(track)
        .ok_or("Het opnamespoor is verdwenen.")?;
    match target.instrument.as_mut() {
        None if pad.is_none() => {
            target
                .clips
                .push(Clip::Audio(take.clip(sound, beat, project.tempo_bpm)))
        }
        Some(device) if device.kind == "drums" => {
            let pad = pad
                .or_else(|| {
                    (36..=127)
                        .chain(0..36)
                        .find(|n| !device.pads.contains_key(&n.to_string()))
                })
                .ok_or("Alle drumpads zijn bezet. Kies in het Rack welke pad je wilt opnemen.")?;
            device.pads.entry(pad.to_string()).or_default().sound = sound.into();
        }
        Some(device) if pad.is_none() && matches!(device.kind.as_str(), "sampler" | "texture") => {
            device.sound = Some(sound.into());
        }
        Some(device) if pad.is_none() && device.kind == "chimera" => {
            if device.corners.is_empty() {
                device.corners = DEFAULT_CORNERS.map(|a| a.key().into()).into();
            }
            let corner = device
                .corners
                .iter()
                .position(|c| Archetype::from_key(c).is_some())
                .unwrap_or(0);
            device.corners[corner] = sound.into();
        }
        _ => return Err("Dit spoor kan de opname niet meer gebruiken.".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyphs::EMBER;
    use crate::{
        AudioEvent, MainMode,
        project_io::{self, LaunchMode, Worker},
        test_ui::{TestUi, text_rect},
    };
    use eframe::egui::{self, FullOutput, Pos2, Shape};
    use nada_core::{Session, project::parse_tuned_notes, rigs::build_crafted_track};
    use std::fs;

    const RATE: u32 = 44_100;

    fn hum() -> Capture {
        let mut frames = vec![[0.; 2]; RATE as usize / 3];
        for (offset, frequency, duration) in
            [(0., 440., 0.22), (0.39, 440., 0.21), (0.81, 440., 0.24)]
        {
            let start = RATE as usize / 3 + (offset * f64::from(RATE)) as usize;
            let length = (duration * f64::from(RATE)) as usize;
            frames.resize(start, [0.; 2]);
            frames.extend((0..length).map(|i| {
                let env = (i.min(length - i) as f32 / 550.).min(1.);
                let phase = std::f32::consts::TAU * frequency * i as f32 / RATE as f32;
                [0.18 * env * phase.sin(); 2]
            }));
        }
        frames.resize(frames.len() + RATE as usize / 3, [0.; 2]);
        Capture {
            base: None,
            track: None,
            beat: 0.,
            rate: RATE,
            channels: 1,
            frames,
        }
    }

    fn send_take(ui: &mut TestUi, take: Capture) {
        ui.audio_events.send(AudioEvent::CaptureEnded).unwrap();
        ui.audio_events.send(AudioEvent::Captured(take)).unwrap();
        ui.studio.poll(&ui.ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.voice_mic.processing.is_some() {
            assert!(Instant::now() < deadline, "voice processing timed out");
            ui.studio.voice_mic_tick(&ui.ctx);
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn route(ui: &mut TestUi, target: VoiceTarget) {
        ui.studio.start_voice_mic(target);
        assert!(
            ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::Capture(None, None, _)))
        );
        ui.studio.finish_voice_mic();
        assert!(
            ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::FinishCapture))
        );
        send_take(ui, hum());
        assert!(!ui.studio.voice_mic.busy());
        assert!(!ui.studio.fault, "{}", ui.studio.status);
    }

    #[test]
    fn window_close_saves_a_spoken_take_at_start_in_a_recovery_project() {
        use crate::test_ui::{window_frame, window_has};
        use eframe::egui::ViewportCommand;

        let mut ui = TestUi::new();
        let root = TestProject::new();
        let (send, _audio) = mpsc::channel();
        let mut worker = Worker::with_project_root(send, root.0.clone());
        ui.studio.start_voice_mic(VoiceTarget::Composer);
        assert!(window_has(
            &window_frame(&mut ui, true),
            ViewportCommand::CancelClose
        ));
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
        );
        send_take(&mut ui, hum());
        assert!(!window_has(
            &window_frame(&mut ui, false),
            ViewportCommand::Close
        ));
        let save = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::SaveVoiceRecovery(_)))
            .unwrap();
        root.run(&mut ui, &mut worker, save);
        let recovery = root.0.join("Herstelopname");
        let project = nada_core::load(&recovery).unwrap();
        let voice = &project.sounds[START_SOUND];
        assert!(voice.is_microphone_recording());
        assert!(recovery.join(&voice.file).is_file());
        assert!(!window_has(
            &window_frame(&mut ui, false),
            ViewportCommand::Close
        ));
        let barrier = ui.commands.try_recv().unwrap();
        assert!(matches!(barrier, Command::CloseBarrier(_)));
        root.run(&mut ui, &mut worker, barrier);
        assert!(window_has(
            &window_frame(&mut ui, false),
            ViewportCommand::Close
        ));
    }

    #[test]
    fn window_close_keeps_guide_stem_as_a_local_sound_before_or_after_worker_handoff() {
        use crate::test_ui::{window_frame, window_has};
        use egui::ViewportCommand;

        for already_sent in [false, true] {
            let mut ui = TestUi::new();
            let dir = TestProject::new();
            let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
            ui.studio.start_voice_mic(VoiceTarget::GuideStem);
            if already_sent {
                ui.studio.finish_voice_mic();
                send_take(&mut ui, hum());
            }
            assert!(window_has(
                &window_frame(&mut ui, true),
                ViewportCommand::CancelClose
            ));
            if !already_sent {
                send_take(&mut ui, hum());
            }
            let record = ui
                .commands
                .try_iter()
                .find(|c| matches!(c, Command::RecordVoice(..)))
                .unwrap();
            dir.run(&mut ui, &mut worker, record);
            let mut closed = false;
            for _ in 0..4 {
                closed = window_has(&window_frame(&mut ui, false), ViewportCommand::Close);
                if closed {
                    break;
                }
                let cmd = ui
                    .commands
                    .try_recv()
                    .expect("pending save or close barrier");
                dir.run(&mut ui, &mut worker, cmd);
            }
            assert!(closed);
            let project = nada_core::load(&dir.0).unwrap();
            let sound = &project.sounds["stem"];
            assert!(sound.is_microphone_recording() && !sound.share_microphone);
            assert!(dir.0.join(&sound.file).is_file());
            assert!(project.tracks.is_empty());
            assert!(ui.studio.pending_change.is_none());
        }
    }

    fn text_with_color(output: &FullOutput, prefix: &str, color: egui::Color32) -> Pos2 {
        fn locate(shape: &Shape, prefix: &str, color: egui::Color32) -> Option<Pos2> {
            match shape {
                Shape::Text(text)
                    if text.galley.text().starts_with(prefix)
                        && text
                            .galley
                            .job
                            .sections
                            .iter()
                            .any(|part| part.format.color == color) =>
                {
                    Some(text.visual_bounding_rect().center())
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|shape| locate(shape, prefix, color)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| locate(&shape.shape, prefix, color))
            .expect(prefix)
    }

    fn play_some(project: &Project, dir: &Path, beat: f64) {
        let session = Session::from_text(dir, &project.to_text().unwrap()).unwrap();
        let mut engine = session.engine(None).unwrap();
        let start = engine.frames_at(beat) as usize;
        let mut output = vec![[0.; 2]; start + SAMPLE_RATE as usize / 2];
        engine.render(&mut output);
        assert!(
            output[start..]
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 1e-4)
        );
    }

    struct TestProject(PathBuf);

    impl TestProject {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nada-mic-{}-{}",
                std::process::id(),
                crate::vibes::fresh_salt()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn open(
            &self,
            ui: &mut TestUi,
            project: &Project,
        ) -> (Worker, mpsc::Receiver<AudioCommand>) {
            nada_core::new_project_from_text(&self.0, &project.to_text().unwrap()).unwrap();
            let (send, audio) = mpsc::channel();
            let mut worker = Worker::for_test(send);
            self.run(ui, &mut worker, Command::Open(self.0.clone()));
            (worker, audio)
        }

        fn run(&self, ui: &mut TestUi, worker: &mut Worker, command: Command) {
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap();
            ui.studio.poll(&ui.ctx);
            assert!(!ui.studio.fault, "{}", ui.studio.status);
        }

        fn save_take(&self, ui: &mut TestUi, worker: &mut Worker, target: VoiceTarget) -> String {
            let before = ui.studio.doc.as_ref().unwrap().project.clone();
            route(ui, target);
            let command = ui
                .commands
                .try_iter()
                .find(|cmd| matches!(cmd, Command::RecordVoice(..)))
                .expect("a single voice edit");
            self.run(ui, worker, command);
            let doc = ui.studio.doc.as_ref().unwrap();
            let name = doc
                .project
                .sounds
                .keys()
                .find(|name| !before.sounds.contains_key(*name))
                .unwrap()
                .clone();
            let wave =
                hound::WavReader::open(self.0.join(&doc.project.sounds[&name].file)).unwrap();
            assert_eq!((wave.spec().sample_rate, wave.spec().channels), (RATE, 1));
            assert!((RATE..RATE * 115 / 100).contains(&wave.duration()));
            let after = doc.project.clone();
            self.run(ui, worker, Command::Undo(false));
            assert_eq!(ui.studio.doc.as_ref().unwrap().project, before);
            self.run(ui, worker, Command::Undo(true));
            assert_eq!(ui.studio.doc.as_ref().unwrap().project, after);
            name
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_click_interrupts_audition_and_the_ember_stop_button_finishes() {
        let mut ui = TestUi::new();
        ui.open_empty_project();
        ui.studio.switch_main_mode(MainMode::Guide);
        ui.studio
            .audition_oneshot(AuditionOwner::SoundLibrary, vec![[0.1; 2]; 96_000].into());
        let idle = ui.draw(vec![]);
        ui.audio.try_iter().for_each(drop);
        ui.click(text_rect(&idle, "Mic").center());
        let commands: Vec<_> = ui.audio.try_iter().collect();
        let quiet = commands
            .iter()
            .position(|cmd| matches!(cmd, AudioCommand::Audition(None)))
            .unwrap();
        let capture = commands
            .iter()
            .position(|cmd| matches!(cmd, AudioCommand::Capture(None, None, _)))
            .unwrap();
        assert!(quiet < capture && ui.studio.audition.owner().is_none());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::Composer
        );

        let active = ui.draw(vec![]);
        let stop = text_with_color(&active, "Stop", EMBER);
        ui.click(stop);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
        );
        assert!(ui.studio.voice_mic.active.is_none());
        assert!(ui.studio.voice_mic.busy());
    }

    #[test]
    fn starting_a_voice_take_interrupts_a_running_sound_lab_audition() {
        let mut ui = TestUi::new();
        ui.studio
            .audition_loop(AuditionOwner::SoundLab, Arc::from([[0.2; 2]; 24]));
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::AuditionLoop(_))
        ));
        ui.studio.start_voice_mic(VoiceTarget::Composer);
        assert!(ui.studio.audition.owner().is_none());
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Audition(None))
        ));
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Capture(None, None, _))
        ));
    }

    #[test]
    fn richting_monitor_switch_stays_put_when_the_recording_stop_button_appears() {
        let mut ui = TestUi::new();
        ui.size = egui::vec2(1280., 760.);
        ui.open_empty_project();
        let rocker = egui::Id::unique("richting_listen_rocker");
        ui.draw(vec![]);
        let corner = ui.ctx.read_response(rocker).unwrap().rect;
        ui.studio.start_voice_mic(VoiceTarget::Composer);
        let frame = ui.draw(vec![]);
        let stop = text_with_color(&frame, "● Stop opname (", EMBER);
        assert!(stop.x < corner.left() && corner.y_range().contains(stop.y));
        assert_eq!(ui.ctx.read_response(rocker).unwrap().rect, corner);
    }

    #[test]
    fn status_bar_stops_the_mic_after_switching_kweek_ground() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neem je lijn op").center());
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Melodie").center());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );
        let out = ui.draw(vec![]);
        let stop = text_with_color(&out, "● Stop opname (", EMBER);
        assert!(stop.y > ui.size.y - 27.);
        ui.click(stop);
        assert!(ui.studio.voice_mic.active.is_none());
        assert_eq!(
            ui.audio
                .try_iter()
                .filter(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                .count(),
            1
        );
    }

    #[test]
    fn leaving_guide_finishes_its_recording_before_switching_workspace() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (_worker, _audio) = dir.open(&mut ui, &Project::default());
        ui.studio.switch_main_mode(MainMode::Guide);
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Mic").center());
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Kweek").center());
        assert_eq!(ui.studio.main_mode, MainMode::Kweek);
        assert!(ui.studio.voice_mic.active.is_none());
        assert_eq!(
            ui.audio
                .try_iter()
                .filter(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                .count(),
            1
        );
        send_take(&mut ui, hum());
        assert!(!ui.studio.voice_mic.busy());
        assert_eq!(ui.studio.agent_nada.messages.len(), 1);
        assert!(ui.studio.agent_nada.messages[0].voice.is_some());
    }

    #[test]
    fn other_mics_are_disabled_while_recording_and_project_switch_discards_the_take() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let doc = ui.open_empty_project();
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neem je lijn op").center());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );
        ui.audio.try_iter().for_each(drop);
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neurie").center());
        assert!(
            ui.audio
                .try_iter()
                .all(|cmd| !matches!(cmd, AudioCommand::Capture(..)))
        );
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );

        // Even a reload of the same path replaces the document the take belongs to.
        ui.replies
            .send(project_io::Event::Loaded(
                doc.clone(),
                true,
                LaunchMode::Normal,
            ))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
        );
        send_take(&mut ui, hum());
        assert!(!ui.studio.voice_mic.busy());
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(
            ui.commands
                .try_iter()
                .all(|cmd| !matches!(cmd, Command::RecordVoice(..)))
        );
    }

    #[test]
    fn guide_composer_keeps_a_trimmed_voice_take_with_the_project_chat() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (_worker, _audio) = dir.open(&mut ui, &Project::default());
        ui.studio.switch_main_mode(MainMode::Guide);
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Mic").center());
        send_take(&mut ui, hum());
        let frames = ui.studio.agent_nada.messages[0]
            .voice
            .as_ref()
            .unwrap()
            .frames
            .clone();
        let seconds = frames.len() as f64 / f64::from(SAMPLE_RATE);
        assert!(seconds > 1.04 && seconds < 1.14);
        assert!(
            VoicePhrase::analyse(&frames)
                .melody(120.)
                .iter()
                .any(|note| note.pitch == 69)
        );

        let requests = crate::agent_nada::mock_worker(&mut ui.studio);
        let prompt = "Hoe kan ik dit ritme kruisen?";
        assert!(ui.studio.ask_agent_nada(&ui.ctx, prompt.into()));
        let (mut request, reply) = requests.try_recv().unwrap();
        let answer = "Voeg een tweede puls toe.";
        request.conversation.record_local_reply(prompt, answer);
        reply
            .send(crate::cloud::Reply::Done(Ok(crate::cloud::Completed::new(
                request.conversation,
                nada_agent::Outcome {
                    answer: answer.into(),
                    committed: false,
                    usage: Default::default(),
                    pending: None,
                    studio_actions: Vec::new(),
                },
            ))))
            .unwrap();
        ui.draw(vec![]);
        ui.studio.load_agent_chat(&dir.0);
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Hoor je idee").center());
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::Audition(Some(heard)) if frames == heard))
        );
        assert_eq!(
            nada_agent::Conversation::load(&dir.0)
                .unwrap()
                .visible_turns(),
            [(prompt.into(), answer.into())]
        );
        assert!(ui.studio.doc.as_ref().unwrap().project.sounds.is_empty());
    }

    #[test]
    fn guide_ground_tone_stops_with_capture_and_the_take_stays_in_proef() {
        let mut ui = TestUi::new();
        ui.size = egui::vec2(1280., 760.);
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        let before = ui.studio.doc.clone().unwrap();
        ui.studio.switch_main_mode(MainMode::Guide);
        ui.studio.open_guide_module(nada_agent::GuideModule {
            workform: nada_core::PlanWorkform::Voice,
            role: None,
            offer: None,
        });
        assert!(ui.studio.voice_mic.ground_tone());
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neem stem op").center());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::GuideStem
        );
        assert!(ui.studio.audition.is(&AuditionOwner::VoiceGround));
        assert!(ui.audio.try_iter().any(|cmd| {
            matches!(cmd, AudioCommand::AuditionLoop(frames)
                if frames.iter().flatten().any(|sample| sample.abs() > 0.01))
        }));
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Houd grondtoon aan").center());
        assert!(ui.studio.audition.owner().is_none());
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Houd grondtoon aan").center());
        assert!(ui.studio.audition.is(&AuditionOwner::VoiceGround));
        ui.studio.finish_voice_mic();
        assert!(ui.studio.audition.owner().is_none());
        send_take(&mut ui, hum());
        let command = ui
            .commands
            .try_iter()
            .find(|command| matches!(command, Command::RecordVoice(..)))
            .unwrap();
        dir.run(&mut ui, &mut worker, command);
        let change = ui.studio.pending_change.as_ref().unwrap();
        let proposed = Project::parse(&change.proposed_text).unwrap();
        assert_eq!(proposed.sounds.len(), 1);
        assert_eq!(proposed.tracks.len(), 1);
        play_some(&proposed, &dir.0, 0.);
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, before.text);
        let wave = change.generated_files[0].clone();
        ui.studio.discard_change();
        assert!(!wave.exists());
    }

    #[test]
    fn new_blank_piece_waits_for_a_guide_stem_and_stilte_keeps_it_quiet_in_proef() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        let before = ui.studio.doc.clone().unwrap();
        ui.studio.start_voice_mic(VoiceTarget::GuideStem);
        ui.commands.try_iter().for_each(drop);

        ui.studio.apply_studio_actions_inner(
            &ui.ctx,
            &[nada_agent::StudioAction {
                new_project: Some(true),
                ..Default::default()
            }],
            None,
        );
        assert!(ui.studio.project_replacement.is_some());
        assert!(ui.commands.try_recv().is_err());
        ui.studio.panic_silence();
        send_take(&mut ui, hum());
        let record = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::RecordVoice(..)))
            .unwrap();
        dir.run(&mut ui, &mut worker, record);

        assert!(ui.studio.project_replacement.is_none());
        assert!(ui.studio.pending_post_load_actions.is_none());
        assert!(!ui.studio.obsidian.creating);
        assert!(!ui.studio.running && !ui.studio.hear_after);
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, before.text);
        let draft = ui.studio.pending_change.as_ref().unwrap();
        assert!(draft.generated_files[0].is_file());
        assert!(!ui.studio.can_keep_proef());
        assert!(
            ui.commands
                .try_iter()
                .all(|command| !matches!(command, Command::ListenChange(..)))
        );
        ui.studio.discard_change();
    }

    #[test]
    fn rack_mic_waits_for_a_pending_save() {
        let mut ui = TestUi::new();
        ui.open_empty_project();
        ui.studio.pending = true;
        ui.studio
            .start_voice_mic(VoiceTarget::StudioTrack("Zang".into()));
        assert!(!ui.studio.voice_mic.busy());
        assert!(
            ui.audio
                .try_iter()
                .all(|cmd| !matches!(cmd, AudioCommand::Capture(..)))
        );
    }

    #[test]
    fn guide_stem_waits_for_the_queued_edit_and_then_offers_the_saved_take() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        route(&mut ui, VoiceTarget::GuideStem);
        let record = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::RecordVoice(..)))
            .unwrap();
        let doc = ui.studio.doc.clone().unwrap();
        let mut edited = doc.project.clone();
        edited.tempo_bpm = 97.;
        ui.studio.edit(&doc, edited);
        assert!(ui.studio.queued);
        worker
            .run(record, &|event| ui.replies.send(event).unwrap())
            .unwrap();
        ui.studio.poll(&ui.ctx);
        let wave = dir.0.join(voice_sound("stem").file);
        assert!(hound::WavReader::open(&wave).unwrap().duration() > 0);
        assert!(ui.studio.pending_change.is_none() && !ui.studio.queued);
        let edit = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::Edit(..)))
            .unwrap();
        worker
            .run(edit, &|event| ui.replies.send(event).unwrap())
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(nada_core::load(&dir.0).unwrap().tempo_bpm, 97.);
        let proof = ui.studio.pending_change.as_ref().unwrap();
        assert_eq!(Project::parse(&proof.proposed_text).unwrap().tempo_bpm, 97.);
        assert!(wave.is_file());
    }

    #[test]
    fn guide_stem_waits_for_agent_nada_and_preserves_a_take_with_a_queued_question() {
        let mut ui = TestUi::new();
        ui.size = egui::vec2(1280., 760.);
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        ui.studio.switch_main_mode(MainMode::Guide);
        ui.studio.open_guide_module(nada_agent::GuideModule {
            workform: nada_core::PlanWorkform::Voice,
            role: None,
            offer: None,
        });
        let requests = crate::agent_nada::mock_worker(&mut ui.studio);
        assert!(
            ui.studio
                .ask_agent_nada(&ui.ctx, "Welke grondtoon hoor je?".into())
        );
        let (_, reply) = requests.try_recv().unwrap();
        ui.studio.start_voice_mic(VoiceTarget::GuideStem);
        assert!(!ui.studio.voice_mic.busy());
        assert!(
            ui.audio
                .try_iter()
                .all(|cmd| !matches!(cmd, AudioCommand::Capture(..)))
        );
        reply
            .send(crate::cloud::Reply::Done(Err("Geen verbinding".into())))
            .unwrap();
        ui.studio.poll(&ui.ctx);

        ui.studio.start_voice_mic(VoiceTarget::GuideStem);
        let question = "Wat kan ik hierna zingen?";
        assert!(ui.studio.ask_agent_nada(&ui.ctx, question.into()));
        ui.studio.poll(&ui.ctx);
        assert!(requests.try_recv().is_err());
        ui.studio.finish_voice_mic();
        send_take(&mut ui, hum());
        let record = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::RecordVoice(..)))
            .unwrap();
        assert!(requests.try_recv().is_err());
        dir.run(&mut ui, &mut worker, record);
        ui.studio.poll(&ui.ctx);
        assert!(requests.try_recv().is_err());
        assert!(ui.studio.pending_change.as_ref().unwrap().generated_files[0].is_file());
        text_rect(&ui.draw(vec![]), question);
    }

    #[test]
    fn a_prompt_waits_through_guide_stem_processing_and_sends_after_cancellation() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (_worker, _audio) = dir.open(&mut ui, &Project::default());
        let requests = crate::agent_nada::mock_worker(&mut ui.studio);
        ui.studio.start_voice_mic(VoiceTarget::GuideStem);
        ui.studio.finish_voice_mic();
        ui.studio.voice_captured(hum(), &ui.ctx);
        assert!(ui.studio.voice_mic.processing.is_some());
        let question = "Wat kan ik hierna zingen?";
        assert!(ui.studio.ask_agent_nada(&ui.ctx, question.into()));
        ui.studio.poll(&ui.ctx);
        assert!(requests.try_recv().is_err());
        ui.studio.voice_document_reset();
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.voice_mic.busy() {
            assert!(Instant::now() < deadline, "voice cancellation timed out");
            ui.studio.voice_mic_tick(&ui.ctx);
            thread::sleep(Duration::from_millis(2));
        }
        ui.studio.poll(&ui.ctx);
        assert_eq!(requests.try_recv().unwrap().0.prompt, question);
        assert!(ui.studio.pending_change.is_none());
    }

    #[test]
    fn active_recording_target_stays_protected_when_another_track_is_armed() {
        let project =
            Project::parse("order = ['Zang', 'Bas']\n[tracks.Zang]\n[tracks.Bas]").unwrap();
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (_worker, _audio) = dir.open(&mut ui, &project);
        let track = Channel::Track("Zang".into());
        let other = Channel::Track("Bas".into());
        for target in [
            VoiceTarget::StudioTrack("Zang".into()),
            VoiceTarget::StudioDrumPad("Zang".into(), 36),
        ] {
            ui.studio.start_voice_mic(target);
            assert!(ui.studio.recording_channel(&track));
            assert!(!ui.studio.recording_channel(&other));
            ui.studio.finish_voice_mic();
            assert!(ui.studio.recording_channel(&track));
            ui.studio.voice_capture_failed("Geen opname".into());
        }
        ui.studio.select(track.clone(), None);
        ui.studio.start_record_mode("audio", None);
        ui.studio.armed = Some("Bas".into());
        assert!(ui.studio.recording_channel(&track));
        assert!(!ui.studio.recording_channel(&other));
    }

    #[test]
    fn midi_take_recovers_after_external_deletion_before_or_after_reload() {
        for reloaded in [true, false] {
            let mut ui = TestUi::new();
            let dir = TestProject::new();
            let mut project = Project::default();
            let instrument = model::device("synth", &project.sounds);
            let name = model::add_track(&mut project, "Toetsen", Some(instrument));
            let (mut worker, _audio) = dir.open(&mut ui, &project);
            ui.studio.prefs.count_in = false;
            ui.studio.start_record_mode("notes", None);
            assert!(ui.studio.recording_channel(&Channel::Track(name.clone())));
            let pitch = crate::organism_keys::Pitch {
                note: 69,
                cents: -13.,
            };
            ui.studio.record_event(&name, pitch, Some(0.7), 3.);
            ui.studio.position.beat = 5.;
            project.tracks.clear();
            project.order.clear();
            project.tempo_bpm = 92.;
            nada_core::commit(&dir.0, &project.to_text().unwrap()).unwrap();
            if reloaded {
                dir.run(&mut ui, &mut worker, Command::Refresh);
            }
            ui.studio.finish_notes();
            let command = ui
                .commands
                .try_iter()
                .find(|cmd| matches!(cmd, Command::RecordNotes(..)))
                .unwrap();
            dir.run(&mut ui, &mut worker, command);
            let saved = nada_core::load(&dir.0).unwrap();
            assert_eq!(saved.tempo_bpm, 92.);
            assert_eq!(saved.order, ["Herstelopname"]);
            let Clip::Notes(clip) = &saved.tracks["Herstelopname"].clips[0] else {
                panic!("MIDI clip")
            };
            let notes = parse_tuned_notes(&clip.notes).unwrap();
            assert_eq!(notes.len(), 1);
            assert_eq!((notes[0].pitch, notes[0].cents), (69, -13.));
            assert_eq!(clip.start_beats + notes[0].start_beats, 3.);
            assert_eq!(notes[0].length_beats, 2.);
            assert!(ui.studio.status.contains("Herstelopname"));
        }
    }

    #[test]
    fn midi_overdub_replays_once_and_keeps_external_and_queued_edits() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::parse("order = ['Toetsen']\n[tracks.Toetsen.instrument]\nkind = 'synth'\n[[tracks.Toetsen.clips]]\nkind = 'notes'\nstart_beats = 0\nlength_beats = 4\nnotes = '0 57 1 0.8'").unwrap();
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        ui.studio.prefs.count_in = false;
        ui.studio.start_record_mode("notes", None);
        let pitch = crate::organism_keys::Pitch {
            note: 69,
            cents: -13.,
        };
        ui.studio.record_event("Toetsen", pitch, Some(0.7), 1.);
        ui.studio.position.beat = 2.;
        ui.studio.finish_notes();
        let record = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::RecordNotes(..)))
            .unwrap();
        let doc = ui.studio.doc.clone().unwrap();
        let mut queued = doc.project.clone();
        queued.master.gain_db = -3.;
        ui.studio.edit(&doc, queued);
        project.tempo_bpm = 97.;
        nada_core::commit(&dir.0, &project.to_text().unwrap()).unwrap();
        dir.run(&mut ui, &mut worker, record);
        let edit = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::Edit(..)))
            .unwrap();
        dir.run(&mut ui, &mut worker, edit);
        let saved = nada_core::load(&dir.0).unwrap();
        assert_eq!(saved.tempo_bpm, 97.);
        assert_eq!(saved.master.gain_db, -3.);
        assert_eq!(saved.order, ["Toetsen"]);
        assert_eq!(saved.tracks["Toetsen"].clips.len(), 1);
        let Clip::Notes(clip) = &saved.tracks["Toetsen"].clips[0] else {
            panic!("MIDI clip")
        };
        let pitches: Vec<_> = parse_tuned_notes(&clip.notes)
            .unwrap()
            .iter()
            .map(|note| (note.pitch, note.cents))
            .collect();
        assert_eq!(pitches, [(57, 0.), (69, -13.)]);
    }

    #[test]
    fn midi_take_survives_an_unreadable_project_in_a_playable_recovery_piece() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let project =
            Project::parse("order = ['Toetsen']\n[tracks.Toetsen.instrument]\nkind = 'synth'")
                .unwrap();
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        ui.studio.prefs.count_in = false;
        ui.studio.start_record_mode("notes", None);
        ui.studio.record_event(
            "Toetsen",
            crate::organism_keys::Pitch {
                note: 69,
                cents: 0.,
            },
            Some(0.8),
            0.,
        );
        ui.studio.position.beat = 1.;
        ui.studio.finish_notes();
        let record = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::RecordNotes(..)))
            .unwrap();
        fs::write(dir.0.join(nada_core::PROJECT_FILE), "broken = [").unwrap();
        let error = worker.run(record, &|_| {}).unwrap_err();
        let recovery = dir.0.join("Herstelopname");
        assert!(error.contains(&recovery.display().to_string()));
        assert_eq!(
            fs::read_to_string(dir.0.join(nada_core::PROJECT_FILE)).unwrap(),
            "broken = ["
        );
        play_some(&nada_core::load(&recovery).unwrap(), &recovery, 0.);
    }

    #[test]
    fn keep_refuses_to_remove_a_track_while_it_is_recording() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let name = model::add_track(&mut project, "Mijn_stem", None);
        let (_worker, _audio) = dir.open(&mut ui, &project);
        let doc = ui.studio.doc.clone().unwrap();
        ui.studio
            .stage_project_proef(&doc, Project::default(), 0., None, None)
            .unwrap();
        ui.studio.guide.proef.as_mut().unwrap().heard_before = true;
        ui.studio.hear_change(false);
        ui.studio.select(Channel::Track(name), None);
        ui.studio.start_record_mode("audio", None);
        assert_eq!(ui.studio.audio_capture, Some(false));
        for force in [false, true] {
            assert!(ui.studio.keep_change(force).is_none());
            assert_eq!(
                ui.studio.status,
                "Stop eerst je opname voordat je het voorstel in je stuk zet."
            );
            assert!(ui.studio.pending_change.is_some());
            assert_eq!(nada_core::load(&dir.0).unwrap(), project);
        }
    }

    #[test]
    fn a_recorded_take_survives_when_its_track_has_disappeared() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let name = model::add_track(&mut project, "Mijn_stem", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        let take = Capture {
            base: ui.studio.doc.clone(),
            track: Some(name),
            ..hum()
        };
        nada_core::commit(&dir.0, &Project::default().to_text().unwrap()).unwrap();
        dir.run(&mut ui, &mut worker, Command::Record(take));
        let path = dir.0.join("sounds/take-01.wav");
        let wav = hound::WavReader::open(&path).unwrap();
        assert!(wav.duration() > 0);
        assert!(ui.studio.status.contains(&path.display().to_string()));
        let saved = nada_core::load(&dir.0).unwrap();
        assert!(saved.tracks.is_empty());
        assert_eq!(saved.sounds["take-01"].file, "sounds/take-01.wav");
        assert!(saved.sounds["take-01"].is_microphone_recording());
    }

    #[test]
    fn transport_and_rack_takes_report_unique_wavs_when_project_text_is_invalid() {
        for rack in [false, true] {
            let mut ui = TestUi::new();
            let dir = TestProject::new();
            let mut project = Project::default();
            let track = model::add_track(&mut project, "Mijn_stem", None);
            let (mut worker, _audio) = dir.open(&mut ui, &project);
            let command = if rack {
                route(&mut ui, VoiceTarget::StudioTrack(track));
                ui.commands
                    .try_iter()
                    .find(|c| matches!(c, Command::RecordVoice(..)))
                    .unwrap()
            } else {
                Command::Record(Capture {
                    base: ui.studio.doc.clone(),
                    track: Some(track),
                    ..hum()
                })
            };
            let folder = dir.0.join("sounds");
            fs::create_dir_all(&folder).unwrap();
            let earlier = folder.join(if rack { "stem.wav" } else { "take-01.wav" });
            fs::write(&earlier, b"eerdere opname").unwrap();
            fs::write(dir.0.join(nada_core::PROJECT_FILE), "broken = [").unwrap();
            let error = worker.run(command, &|_| {}).unwrap_err();
            let path = folder.join(if rack { "stem-2.wav" } else { "take-02.wav" });
            assert!(error.contains(&path.display().to_string()), "{error}");
            assert!(hound::WavReader::open(path).unwrap().duration() >= RATE);
            assert_eq!(fs::read(earlier).unwrap(), b"eerdere opname");
            assert_eq!(
                fs::read_to_string(dir.0.join(nada_core::PROJECT_FILE)).unwrap(),
                "broken = ["
            );
        }
    }

    #[test]
    fn rack_takes_survive_a_revision_conflict_and_recover_a_vanished_pad_as_a_sound() {
        for removed in [false, true] {
            let mut ui = TestUi::new();
            let dir = TestProject::new();
            let mut project = Project::default();
            let track = model::add_track(
                &mut project,
                "Kit",
                Some(model::device("drums", &Default::default())),
            );
            let (mut worker, _audio) = dir.open(&mut ui, &project);
            route(&mut ui, VoiceTarget::StudioDrumPad(track.clone(), 42));
            let command = ui
                .commands
                .try_iter()
                .find(|c| matches!(c, Command::RecordVoice(..)))
                .unwrap();
            if removed {
                project.tracks.remove(&track);
                project.order.clear();
            }
            project.tempo_bpm += 1.;
            nada_core::commit(&dir.0, &project.to_text().unwrap()).unwrap();
            let path = dir.0.join("sounds/stem.wav");
            if removed {
                dir.run(&mut ui, &mut worker, command);
                assert!(ui.studio.status.contains(&path.display().to_string()));
                let after = nada_core::load(&dir.0).unwrap();
                assert!(after.tracks.is_empty());
                assert!(after.sounds["stem"].is_microphone_recording());
            } else {
                let error = worker.run(command, &|_| {}).unwrap_err();
                assert!(error.contains(&path.display().to_string()), "{error}");
                assert_eq!(nada_core::load(&dir.0).unwrap(), project);
            }
            assert!(hound::WavReader::open(path).unwrap().duration() >= RATE);
        }
    }

    #[test]
    fn edit_queued_while_a_rack_take_is_saving_keeps_the_take_and_the_edit() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let track = model::add_track(&mut project, "Mijn_stem", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        route(&mut ui, VoiceTarget::StudioTrack(track.clone()));
        let record = ui
            .commands
            .try_iter()
            .find(|c| matches!(c, Command::RecordVoice(..)))
            .unwrap();
        let base = ui.studio.doc.clone().unwrap();
        let mut edit = base.project.clone();
        edit.master.gain_db = -12.;
        ui.studio.edit(&base, edit);
        assert!(ui.studio.queued);
        dir.run(&mut ui, &mut worker, record);
        let edit = ui
            .commands
            .try_iter()
            .find(|c| matches!(c, Command::Edit(..)))
            .unwrap();
        dir.run(&mut ui, &mut worker, edit);
        let saved = nada_core::load(&dir.0).unwrap();
        assert_eq!(saved.master.gain_db, -12.);
        let Clip::Audio(clip) = &saved.tracks[&track].clips[0] else {
            panic!("expected rack recording")
        };
        assert!(saved.sounds[&clip.sound].is_microphone_recording());
    }

    #[test]
    fn transport_take_keeps_its_wav_if_an_editor_wins_the_commit_race() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let track = model::add_track(&mut project, "Mijn_stem", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        let take = Capture {
            base: ui.studio.doc.clone(),
            track: Some(track),
            ..hum()
        };
        project.tempo_bpm += 1.;
        nada_core::commit(&dir.0, &project.to_text().unwrap()).unwrap();
        project.tempo_bpm += 1.;
        let external = project.to_text().unwrap();
        let error = worker
            .run(Command::Record(take), &|event| {
                if matches!(event, project_io::Event::RecordingBase(_)) {
                    nada_core::commit(&dir.0, &external).unwrap();
                }
            })
            .unwrap_err();
        let path = dir.0.join("sounds/take-01.wav");
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(hound::WavReader::open(path).unwrap().duration() >= RATE);
        assert_eq!(nada_core::load(&dir.0).unwrap(), project);
    }

    #[test]
    fn transport_microphone_take_requires_explicit_sharing_for_a_cloud_transform() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let track = model::add_track(&mut project, "Zang", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        let take = Capture {
            base: ui.studio.doc.clone(),
            track: Some(track.clone()),
            ..hum()
        };
        dir.run(&mut ui, &mut worker, Command::Record(take));
        let doc = ui.studio.doc.clone().unwrap();
        let Clip::Audio(clip) = &doc.project.tracks[&track].clips[0] else {
            panic!("expected recorded clip")
        };
        assert!(doc.project.sounds[&clip.sound].is_microphone_recording());
        ui.studio.sound.mode = crate::panels::Mode::Transform;
        ui.studio.sound.sources[0] = clip.sound.clone();
        let mut frame = ui.ctx.run_ui(egui::RawInput::default(), |body| {
            ui.studio.sound_maker(body, &doc)
        });
        frame.textures_delta.clear();
        text_rect(&frame, "Deel opname en maak takes");
    }

    #[test]
    fn guide_records_cadence_melody_and_a_playable_sample_weave() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        let tempo = ui.studio.doc.as_ref().unwrap().project.tempo_bpm;

        route(&mut ui, VoiceTarget::GuideCrafterRhythm);
        let spec = &ui.studio.guide.crafter.spec;
        assert_eq!(spec.vocal_rhythm.len(), 3);
        let mut rhythm = Project::default();
        let track = build_crafted_track(&mut rhythm, spec);
        let Clip::Notes(clip) = &rhythm.tracks[&track].clips[0] else {
            panic!("expected rhythm notes")
        };
        let actual = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(
            actual
                .iter()
                .map(|note| note.start_beats)
                .collect::<Vec<_>>(),
            spec.vocal_rhythm
                .iter()
                .map(|onset| onset.beat)
                .collect::<Vec<_>>()
        );
        assert!((actual[2].start_beats - actual[0].start_beats - 0.81 * tempo / 60.).abs() < 0.1);

        route(&mut ui, VoiceTarget::GuideCrafterMelody);
        let notes = &ui.studio.guide.crafter.spec.vocal_melody;
        assert_eq!(notes.len(), 3);
        assert!(
            notes
                .iter()
                .all(|note| note.pitch == 69 && note.cents.abs() < 5.)
        );

        let name = dir.save_take(&mut ui, &mut worker, VoiceTarget::GuideCrafterLayer);
        let spec = &ui.studio.guide.crafter.spec;
        assert_eq!(spec.sample_name.as_deref(), Some(name.as_str()));
        assert_eq!(
            spec.organic_layer,
            nada_core::rigs::OrganicLayer::NeuralSampleWeave
        );
        let mut project = ui.studio.doc.as_ref().unwrap().project.clone();
        build_crafted_track(&mut project, spec);
        assert!(
            project.tracks.values().any(|track| track
                .instrument
                .as_ref()
                .unwrap()
                .corners
                .contains(&name))
        );
        play_some(&project, &dir.0, 0.);
    }

    #[test]
    fn kweek_hum_becomes_own_line_before_and_after_a_project_and_ear_lifts_playable_notes() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Melodie").center());
        for project in [false, true] {
            let dir = TestProject::new();
            let worker = if project {
                let (mut worker, audio) = dir.open(&mut ui, &Project::default());
                dir.save_take(
                    &mut ui,
                    &mut worker,
                    VoiceTarget::KweekSpecimen(Ground::Melody),
                );
                Some((worker, audio))
            } else {
                route(&mut ui, VoiceTarget::KweekSpecimen(Ground::Melody));
                assert!(
                    ui.commands
                        .try_iter()
                        .all(|cmd| !matches!(cmd, Command::RecordVoice(..)))
                );
                None
            };
            let out = ui.draw(vec![]);
            text_rect(&out, "Je stem");
            let hint = text_rect(&out, "Jouw lijn");
            ui.audio.try_iter().for_each(drop);
            ui.click(hint.center());
            assert!(ui.audio.try_iter().any(|cmd| matches!(cmd, AudioCommand::Audition(Some(frames)) if frames.len() > SAMPLE_RATE as usize && frames.iter().any(|f| f[0].abs() > 0.1))));

            if worker.is_none() {
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Glijdende stemlijn").center());
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Behoud").center());
                let candidate = ui
                    .commands
                    .try_iter()
                    .find_map(|cmd| match cmd {
                        Command::NewKweek(project) => Some(project),
                        _ => None,
                    })
                    .expect("the recorded line can seed a new Kweek part");
                let track = &candidate.tracks[&candidate.order[0]];
                let Clip::Notes(clip) = &track.clips[0] else {
                    panic!("expected a grown line")
                };
                assert!(
                    parse_tuned_notes(&clip.notes)
                        .unwrap()
                        .iter()
                        .any(|note| note.pitch == 69)
                );
            }
            if let Some((mut worker, _audio)) = worker {
                ui.studio.cue = 3.25;
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Neurie").center());
                assert!(matches!(
                    ui.studio.voice_mic.active.as_ref().map(|a| &a.target),
                    Some(VoiceTarget::EarHum)
                ));
                ui.draw(vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
                assert!(
                    ui.audio
                        .try_iter()
                        .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                );
                send_take(&mut ui, hum());
                let edit = ui
                    .commands
                    .try_iter()
                    .find(|cmd| matches!(cmd, Command::Edit(..)))
                    .unwrap();
                dir.run(&mut ui, &mut worker, edit);
                let doc = ui.studio.doc.as_ref().unwrap();
                let Clip::Notes(clip) = &doc.project.tracks["Ear"].clips[0] else {
                    panic!("expected an Ear note clip")
                };
                assert_eq!(clip.start_beats, 3.25);
                assert!(
                    parse_tuned_notes(&clip.notes)
                        .unwrap()
                        .iter()
                        .all(|note| note.pitch == 69)
                );
                play_some(&doc.project, &dir.0, 3.25);
                dir.run(&mut ui, &mut worker, Command::Undo(false));
                assert!(
                    !ui.studio
                        .doc
                        .as_ref()
                        .unwrap()
                        .project
                        .tracks
                        .contains_key("Ear")
                );
            }
        }
    }

    #[test]
    fn studio_sound_targets_bind_in_one_edit_at_the_original_track_and_beat() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let fixture = VoiceTake::trim(hum()).unwrap();
        fs::create_dir(dir.0.join("sounds")).unwrap();
        fs::write(
            dir.0.join("sounds/reference.wav"),
            &*project_io::voice_wave(&fixture).unwrap(),
        )
        .unwrap();
        project
            .sounds
            .insert("reference".into(), voice_sound("reference"));
        for kind in ["sampler", "texture", "chimera", "drums"] {
            let device = model::device(kind, &project.sounds);
            model::add_track(&mut project, kind, Some(device));
        }
        model::add_track(&mut project, "Spraak", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        for kind in ["sampler", "texture", "chimera", "drums", "Spraak"] {
            ui.studio.cue = 4.25;
            let target = if kind == "drums" {
                VoiceTarget::StudioDrumPad(kind.into(), 45)
            } else {
                VoiceTarget::StudioTrack(kind.into())
            };
            let name = dir.save_take(&mut ui, &mut worker, target);
            let track = &ui.studio.doc.as_ref().unwrap().project.tracks[kind];
            match kind {
                "Spraak" => {
                    let Clip::Audio(clip) = &track.clips[0] else {
                        panic!("expected audio clip")
                    };
                    assert_eq!(clip.start_beats, 4.25);
                    assert_eq!(clip.sound, name);
                }
                "chimera" => assert!(track.instrument.as_ref().unwrap().corners.contains(&name)),
                "drums" => assert_eq!(track.instrument.as_ref().unwrap().pads["45"].sound, name),
                _ => assert_eq!(
                    track.instrument.as_ref().unwrap().sound.as_deref(),
                    Some(name.as_str())
                ),
            }
        }
        let name = dir.save_take(&mut ui, &mut worker, VoiceTarget::Sounds);
        assert!(
            ui.studio
                .doc
                .as_ref()
                .unwrap()
                .assets
                .sound_frames(&name)
                .is_some()
        );
    }

    #[test]
    fn songkits_and_paint_get_the_committed_voice_sound() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());

        let songkit = dir.save_take(&mut ui, &mut worker, VoiceTarget::SongkitsVoiceDna);
        assert_eq!(
            ui.studio.songkits.own_sound_dna.as_deref(),
            Some(songkit.as_str())
        );
        let doc = ui.studio.doc.as_ref().unwrap();
        assert!(doc.project.tracks.values().any(|track| {
            track
                .instrument
                .as_ref()
                .unwrap()
                .corners
                .contains(&songkit)
        }));
        play_some(&doc.project, &dir.0, 0.);

        dir.save_take(&mut ui, &mut worker, VoiceTarget::PaintCanvas);
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.paint.canvas().is_none() && Instant::now() < deadline {
            ui.studio.paint_tick(&ui.ctx);
            thread::sleep(Duration::from_millis(5));
        }
        let canvas = ui
            .studio
            .paint
            .canvas()
            .expect("recorded spectrogram is ready");
        let col = canvas.cols() / 2;
        assert!((0..canvas.rows()).any(|row| canvas.cell(col, row).unwrap().energy > 1e-3));
    }

    #[test]
    fn short_quiet_take_is_trimmed_and_keeps_its_pitch() {
        let mut capture = hum();
        capture.frames.fill([0.; 2]);
        let start = RATE as usize / 5;
        for (i, sample) in capture.frames[start..start + 1400].iter_mut().enumerate() {
            *sample = [0.000_12 * (std::f32::consts::TAU * 440. * i as f32 / RATE as f32).sin(); 2];
        }
        let take = VoiceTake::trim(capture).unwrap();
        assert!(take.seconds() >= 0.03 && take.seconds() < 0.1);
        assert!(take.frames.iter().any(|frame| frame[0] > 0.000_11));
        assert!(
            cadence::analyse_melody(&take.playback().unwrap(), 120.)
                .iter()
                .any(|note| note.pitch == 69)
        );
    }

    #[test]
    fn silence_and_capture_error_leave_the_document_untouched_and_mic_reusable() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        let mut silent = hum();
        silent.frames.fill([0.; 2]);
        send_take(&mut ui, silent);
        assert_eq!(ui.studio.status, NO_SOUND);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(!ui.studio.voice_mic.busy());

        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        ui.audio_events
            .send(AudioEvent::CaptureFailed(NO_MIC.into()))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(ui.studio.status, NO_MIC);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(!ui.studio.voice_mic.busy());
        assert!(ui.commands.try_recv().is_err());

        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        assert!(ui.studio.voice_mic.active.is_some());
    }
}
