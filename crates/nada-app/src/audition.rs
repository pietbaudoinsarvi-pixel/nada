//! Ownership of temporary sound and arrangement previews.
use super::{AudioCommand, Channel, Command, Document, Instant, Project, Studio};
use nada_core::{Frame, SAMPLE_RATE};
use std::{path::Path, sync::Arc, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AuditionOwner {
    StartSketch,
    StartBed,
    Journey,
    JourneyGround,
    SoundLab,
    AgentVoice(usize),
    GuideCard(String),
    EarGlimpse(String),
    GuideCrafter,
    Kweek,
    Paint,
    Staging(String),
    SoundLibrary,
    VoiceGround,
    CountIn,
    PianoNote(u8),
}

impl AuditionOwner {
    pub(crate) fn staging(path: &Path) -> Self {
        Self::Staging(path.to_string_lossy().into_owned())
    }
}

const EAR_PHRASE: u64 = 3 * SAMPLE_RATE as u64 / 4;

enum EarBaseline {
    Saved,
    Heard,
    Prepared(Box<Project>),
}

enum EarStage {
    Insert,
    Anchored {
        start: u64,
        before: u64,
        total: u64,
    },
    Preparing(EarBaseline),
    Before {
        candidate: Box<Project>,
        start: Option<u64>,
    },
    Installing,
    After {
        start: u64,
    },
}

struct EarAudition {
    lesson: Option<crate::StepSnapshot>,
    token: u64,
    beat: f64,
    started_transport: bool,
    held: bool,
    changed_project: bool,
    base: Option<Arc<Document>>,
    bands: Option<[f64; 4]>,
    cancel_render: Option<Arc<std::sync::atomic::AtomicBool>>,
    stage: EarStage,
}

impl EarAudition {
    fn after_frames(&self) -> u64 {
        if self.held {
            8 * u64::from(SAMPLE_RATE) - EAR_PHRASE
        } else {
            EAR_PHRASE
        }
    }
}

#[derive(Default)]
pub(crate) struct AuditionCoordinator {
    owner: Option<AuditionOwner>,
    ear: Option<EarAudition>,
    started: Option<Instant>,
    deadline: Option<Instant>,
    guide_started_play: bool,
    sound_name: Option<String>,
}

impl AuditionCoordinator {
    pub(crate) fn owner(&self) -> Option<&AuditionOwner> {
        self.owner.as_ref()
    }

    pub(crate) fn is(&self, owner: &AuditionOwner) -> bool {
        self.owner() == Some(owner)
    }

    pub(crate) fn started(&self) -> Option<Instant> {
        self.started
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub(crate) fn sound_name(&self) -> Option<&str> {
        self.sound_name.as_deref()
    }

    pub(crate) fn guide_card(&self) -> Option<&str> {
        match self.owner()? {
            AuditionOwner::GuideCard(card) => Some(card),
            _ => None,
        }
    }

    pub(super) fn begin(&mut self, duration: Option<Duration>) {
        let now = Instant::now();
        self.started = Some(now);
        self.deadline = duration.map(|duration| now + duration);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuditionEnd {
    Interrupted,
    Finished,
    ProjectReplacement,
}

impl Studio {
    pub(crate) fn claim_audition(&mut self, next: AuditionOwner) {
        if !self.audition.is(&next) {
            self.stop_all_auditions();
            self.audition.owner = Some(next);
        }
    }

    pub(crate) fn audition_oneshot(&mut self, owner: AuditionOwner, frames: Arc<[Frame]>) {
        self.claim_audition(owner);
        self.audition.begin(Some(Duration::from_secs_f64(
            frames.len() as f64 / f64::from(SAMPLE_RATE),
        )));
        self.audio(AudioCommand::Audition(Some(frames)));
    }

    pub(crate) fn audition_library(&mut self, name: &str, frames: Arc<[Frame]>) {
        self.audition_oneshot(AuditionOwner::SoundLibrary, frames);
        self.audition.sound_name = Some(name.into());
    }

    pub(crate) fn audition_loop(&mut self, owner: AuditionOwner, frames: Arc<[Frame]>) {
        self.claim_audition(owner);
        self.audition.begin(None);
        self.audio(if self.audition.is(&AuditionOwner::StartBed) {
            AudioCommand::GroundLoop(frames)
        } else {
            AudioCommand::AuditionLoop(frames)
        });
    }

    pub(crate) fn release_audition(&mut self, owner: &AuditionOwner) {
        if self.audition.is(owner) {
            self.stop_all_auditions();
        }
    }

    pub(crate) fn stop_all_auditions(&mut self) {
        self.end_audition(AuditionEnd::Interrupted);
    }

    pub(crate) fn replace_audition_project(&mut self) {
        self.end_audition(AuditionEnd::ProjectReplacement);
    }

    fn end_audition(&mut self, end: AuditionEnd) {
        let old = std::mem::take(&mut self.audition);
        let Some(owner) = old.owner else {
            return;
        };
        match owner {
            AuditionOwner::Journey => {
                self.end_journey_preview(end == AuditionEnd::ProjectReplacement);
                return;
            }
            AuditionOwner::EarGlimpse(_) => {
                let Some(ear) = old.ear else { return };
                if let Some(flag) = &ear.cancel_render {
                    flag.store(true, std::sync::atomic::Ordering::Release);
                }
                if matches!(ear.stage, EarStage::Anchored { .. }) {
                    if end != AuditionEnd::Finished {
                        self.audio(AudioCommand::CancelPair(ear.token));
                    }
                    return;
                }
                if matches!(ear.stage, EarStage::Insert) {
                    if end != AuditionEnd::Finished {
                        self.audio(AudioCommand::CancelGlimpse);
                    }
                    if ear.started_transport {
                        // The callback returns to this cue on the final sample.
                        self.running = false;
                        self.position.beat = self.cue;
                    }
                } else if end != AuditionEnd::ProjectReplacement {
                    if ear.changed_project {
                        self.restore_heard_project();
                    }
                    if ear.started_transport && self.running {
                        self.set_transport(false);
                    }
                }
                return;
            }
            AuditionOwner::GuideCard(_) => {
                if end == AuditionEnd::ProjectReplacement {
                    // The project being installed takes over the temporary arrangement.
                    return;
                }
                self.restore_heard_project();
                if old.guide_started_play && self.running {
                    self.set_transport(false);
                }
                return;
            }
            AuditionOwner::PianoNote(pitch) => {
                self.audio(AudioCommand::Key(pitch, None));
                return;
            }
            AuditionOwner::StartSketch | AuditionOwner::StartBed
                if end != AuditionEnd::Finished =>
            {
                self.cancel_start_sketch()
            }
            AuditionOwner::SoundLibrary => self.library.preset_job = None,
            AuditionOwner::SoundLab => self.cancel_sound_lab_preview(),
            AuditionOwner::GuideCrafter => self.clear_craft_preview(),
            AuditionOwner::Kweek => self.clear_kweek_request(),
            AuditionOwner::Paint => self.clear_paint_preview(),
            _ => {}
        }
        if end != AuditionEnd::Finished && old.started.is_some() {
            self.audio(AudioCommand::Audition(None));
        }
    }

    pub(crate) fn finish_audition(&mut self, ctx: &eframe::egui::Context) {
        self.advance_ear_preview();
        if let Some(deadline) = self.audition.deadline() {
            let now = Instant::now();
            if now >= deadline {
                self.end_audition(AuditionEnd::Finished);
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(deadline - now);
            }
        }
    }

    fn claim_ear(&mut self, title: &str, beat: f64, stage: EarStage) -> u64 {
        // A second tap restarts even when its label is identical.
        self.stop_all_auditions();
        self.claim_audition(AuditionOwner::EarGlimpse(title.to_owned()));
        self.audition.begin(None);
        let token = super::next_barrier_tag();
        self.audition.ear = Some(EarAudition {
            lesson: self.tutorial_input_stamp().filter(|_| {
                self.info_view
                    && self
                        .last_hover_info
                        .as_ref()
                        .and_then(|info| info.channel())
                        .is_some_and(|channel| channel.name() == "warme_bas")
            }),
            token,
            beat,
            started_transport: !self.running,
            held: false,
            changed_project: false,
            base: self.doc.clone(),
            bands: None,
            cancel_render: None,
            stage,
        });
        token
    }

    pub(crate) fn start_ear_glimpse(&mut self, channel: Channel, fx_index: usize, title: &str) {
        if self.is_recording_any() || self.doc.is_none() {
            return;
        }
        let Some(device) = self.lens_device(&channel, Some(fx_index)) else {
            return;
        };
        let token = self.claim_ear(title, self.cue, EarStage::Insert);
        let cue = (!self.running).then_some(self.cue);
        self.running = true;
        self.audio(AudioCommand::Glimpse {
            channel,
            fx_index,
            device,
            token,
            cue,
        });
    }

    pub(crate) fn start_ear_preview(&mut self, title: &str, candidate: Project, beat: f64) {
        self.start_ear_candidate(
            title,
            crate::project_io::EarCandidate::Project(Box::new(candidate)),
            beat,
        );
    }

    pub(crate) fn start_ear_candidate(
        &mut self,
        title: &str,
        candidate: crate::project_io::EarCandidate,
        beat: f64,
    ) {
        if self.is_recording_any() {
            return;
        }
        let Some(base) = self.doc.clone() else { return };
        let token = self.claim_ear(title, beat, EarStage::Preparing(EarBaseline::Saved));
        if let crate::project_io::EarCandidate::Anchored(_, _, flag) = &candidate
            && let Some(ear) = &mut self.audition.ear
        {
            ear.cancel_render = Some(flag.clone());
        }
        self.send(Command::PrepareEar {
            base,
            reference: None,
            candidate,
            beat,
            tag: token,
        });
    }

    /// The heard proposal may omit or replace the insert selected on the saved rack.
    /// Compare a temporary copy of that actual graph, retaining the control's
    /// configured DSP parameters and the previous audition owner.
    pub(crate) fn ear_missing(
        &mut self,
        token: u64,
        channel: Channel,
        fx_index: usize,
        device: nada_core::live::DeviceIdentity,
        heard: Box<Project>,
    ) {
        if !self.ear_matches(token) {
            return;
        }
        let Some(ear) = &mut self.audition.ear else {
            return;
        };
        let Some(base) = ear
            .base
            .clone()
            .filter(|base| self.doc.as_ref().is_some_and(|doc| Arc::ptr_eq(doc, base)))
        else {
            self.stop_all_auditions();
            return;
        };
        let Some(original) = channel.fx(&base.project).get(fx_index) else {
            self.stop_all_auditions();
            return;
        };
        if !device.matches(original) {
            self.stop_all_auditions();
            return;
        }
        let Some(name) = &original.name else {
            self.stop_all_auditions();
            return;
        };

        // The audio thread never started this missing target.
        self.running = !ear.started_transport;
        let beat = if self.running {
            self.position.beat
        } else {
            self.cue
        };
        ear.beat = beat;
        let (reference, candidate) =
            if channel.track(&heard).is_some() || channel.bus(&heard).is_some() {
                let mut project = heard.clone();
                let chain = channel.fx_mut(&mut project);
                let mut added = original.clone();
                added.bypass = false;
                added.name = Some(crate::model::unique(name, |s| {
                    chain.iter().any(|d| d.name.as_deref() == Some(s))
                }));
                chain.insert(fx_index.min(chain.len()), added);
                ear.stage = EarStage::Preparing(EarBaseline::Heard);
                (heard, project)
            } else {
                // The whole channel is absent in the proposal. Isolate the same
                // insert on the saved rack so that only this effect changes.
                let mut before = Box::new(base.project.clone());
                let mut after = before.clone();
                channel.fx_mut(&mut before)[fx_index].bypass = true;
                channel.fx_mut(&mut after)[fx_index].bypass = false;
                ear.stage = EarStage::Preparing(EarBaseline::Prepared(before.clone()));
                (before, after)
            };
        self.send(Command::PrepareEar {
            base,
            reference: Some(reference),
            candidate: crate::project_io::EarCandidate::Project(candidate),
            beat,
            tag: token,
        });
    }

    pub(crate) fn hold_ear_glimpse(&mut self, held: bool) {
        let Some(ear) = &mut self.audition.ear else {
            return;
        };
        ear.held = held;
        if matches!(ear.stage, EarStage::Insert) {
            self.audio(AudioCommand::HoldGlimpse(held));
        } else if !held {
            self.advance_ear_preview();
        }
    }

    pub(crate) fn ear_restores_project(&self) -> bool {
        self.audition
            .ear
            .as_ref()
            .is_some_and(|ear| ear.changed_project)
    }

    pub(crate) fn ear_bands(&self, title: &str) -> Option<[f64; 4]> {
        if self.ear_base_changed()
            || !matches!(self.audition.owner(),Some(AuditionOwner::EarGlimpse(t)) if t==title)
        {
            return None;
        }
        self.audition.ear.as_ref()?.bands
    }

    pub(crate) fn receive_ear_bands(&mut self, tag: u64, bands: [f64; 4]) {
        if let Some(ear) = self.audition.ear.as_mut().filter(|ear| ear.token == tag) {
            ear.bands = bands.iter().all(|v| v.is_finite()).then_some(bands);
        }
    }

    pub(crate) fn ear_matches(&self, token: u64) -> bool {
        self.audition
            .ear
            .as_ref()
            .is_some_and(|ear| ear.token == token)
    }

    pub(crate) fn ear_finished(&mut self, token: u64) {
        if self.ear_matches(token) {
            self.tutorial_confirm_from(
                self.audition.ear.as_ref().and_then(|e| e.lesson),
                crate::StepGoal::LensHear,
            );
            self.end_audition(AuditionEnd::Finished);
        }
    }

    pub(crate) fn ear_preview_phase(&self, title: &str) -> f32 {
        if !matches!(self.audition.owner(), Some(AuditionOwner::EarGlimpse(owner)) if owner == title)
        {
            return 0.0;
        }
        let Some(ear) = &self.audition.ear else {
            return 0.0;
        };
        let progress = |start: u64, length: u64| {
            (self.position.output_frame.saturating_sub(start) as f32 / length as f32).min(1.0)
        };
        match &ear.stage {
            EarStage::Anchored {
                start,
                before,
                total,
            } => {
                let elapsed = self.position.output_frame.saturating_sub(*start);
                if elapsed <= *before {
                    0.5 * elapsed as f32 / (*before).max(1) as f32
                } else {
                    0.5 + 0.5
                        * ((elapsed - *before) as f32 / (*total - *before).max(1) as f32).min(1.)
                }
            }
            EarStage::Before {
                start: Some(start), ..
            } => 0.5 * progress(*start, EAR_PHRASE),
            EarStage::Installing => 0.5,
            EarStage::After { start } => {
                let length = ear.after_frames();
                0.5 + 0.5 * progress(*start, length)
            }
            _ => 0.0,
        }
    }

    pub(crate) fn play_ear_pair(
        &mut self,
        token: u64,
        result: Result<crate::project_io::EarPair, String>,
    ) {
        if !self.ear_matches(token) {
            return;
        }
        if self.ear_base_changed() {
            self.stop_all_auditions();
            return;
        }
        match result {
            Ok(pair) => {
                let Some(ear) = &mut self.audition.ear else {
                    return;
                };
                ear.stage = EarStage::Anchored {
                    start: self.position.output_frame,
                    before: pair.before_len as u64,
                    total: pair.frames.len() as u64,
                };
                self.audio(AudioCommand::AuditionPair(
                    token,
                    crate::audio::PairAudio::Take(pair.frames),
                ));
            }
            Err(e) => {
                self.stop_all_auditions();
                self.error(e);
            }
        }
    }

    pub(crate) fn ear_prepared(&mut self, token: u64, result: Result<Box<Project>, String>) {
        if !self.ear_matches(token) {
            return;
        }
        let candidate = match result {
            Ok(candidate) => candidate,
            Err(error) => {
                self.stop_all_auditions();
                self.error(error);
                return;
            }
        };
        let Some(ear) = &mut self.audition.ear else {
            return;
        };
        let stage = std::mem::replace(
            &mut ear.stage,
            EarStage::Before {
                candidate,
                start: None,
            },
        );
        let EarStage::Preparing(baseline) = stage else {
            ear.stage = stage;
            return;
        };
        let change = match baseline {
            EarBaseline::Saved if self.hear_after && self.pending_change.is_some() => {
                Some(Command::Restore)
            }
            EarBaseline::Prepared(reference) => ear
                .base
                .as_ref()
                .map(|base| Command::Preview(base.clone(), reference)),
            _ => None,
        };
        if let Some(change) = change {
            ear.changed_project = true;
            self.send(Command::EarBarrier(token, Box::new(change)));
        } else {
            self.ear_installed(token, Ok(()));
        }
    }

    pub(crate) fn ear_installed(&mut self, token: u64, result: Result<(), String>) {
        if !self.ear_matches(token) {
            return;
        }
        if let Err(error) = result {
            self.stop_all_auditions();
            self.error(error);
            return;
        }
        if self.ear_base_changed() {
            self.stop_all_auditions();
            return;
        }
        let Some(ear) = &mut self.audition.ear else {
            return;
        };
        match &mut ear.stage {
            EarStage::Before { start, .. } if start.is_none() => {
                *start = Some(self.position.output_frame)
            }
            EarStage::Installing => {
                ear.stage = EarStage::After {
                    start: self.position.output_frame,
                }
            }
            _ => return,
        }
        let beat = ear.beat;
        self.seek(beat);
        if !self.running {
            self.set_transport(true);
        }
    }

    fn ear_base_changed(&self) -> bool {
        self.audition
            .ear
            .as_ref()
            .filter(|ear| !matches!(ear.stage, EarStage::Insert))
            .and_then(|ear| ear.base.as_ref())
            .is_some_and(|base| self.doc.as_ref().is_none_or(|doc| !Arc::ptr_eq(doc, base)))
    }

    fn advance_ear_preview(&mut self) {
        if self.ear_base_changed() {
            self.stop_all_auditions();
            return;
        }
        let Some(ear) = &mut self.audition.ear else {
            return;
        };
        match &ear.stage {
            EarStage::Before {
                start: Some(start), ..
            } if self.position.output_frame.saturating_sub(*start) >= EAR_PHRASE => {
                let token = ear.token;
                if let EarStage::Before { candidate, .. } =
                    std::mem::replace(&mut ear.stage, EarStage::Installing)
                    && let Some(base) = &ear.base
                {
                    ear.changed_project = true;
                    let preview = Command::Preview(base.clone(), candidate);
                    self.send(Command::EarBarrier(token, Box::new(preview)));
                }
            }
            EarStage::After { start } => {
                let length = ear.after_frames();
                if self.position.output_frame.saturating_sub(*start) >= length {
                    self.end_audition(AuditionEnd::Finished);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn play_guide_audition(&mut self) {
        debug_assert!(self.audition.guide_card().is_some());
        if !self.running {
            self.audition.guide_started_play = true;
            self.set_transport(true);
        }
    }

    pub(crate) fn hear_note(&mut self, pitch: u8) {
        let owner = AuditionOwner::PianoNote(pitch);
        self.release_audition(&owner);
        self.claim_audition(owner);
        self.audition.begin(Some(Duration::from_millis(140)));
        self.audio(AudioCommand::Key(pitch, Some(0.8)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, MainMode, PendingChange, test_ui::TestUi};

    fn frames() -> Arc<[Frame]> {
        Arc::from([[0.25; 2]; 480])
    }

    #[test]
    fn lens_ear_owns_transport_and_rejects_late_comparison_results() {
        let mut ui = TestUi::new();
        drop(ui.open_empty_project());
        Arc::get_mut(ui.studio.doc.as_mut().unwrap())
            .unwrap()
            .project
            .master
            .fx
            .push(nada_core::project::Device {
                name: Some("herinner".into()),
                kind: "memory".into(),
                ..Default::default()
            });
        let base = ui.studio.doc.clone().unwrap();
        ui.studio.cue = 4.0;
        ui.studio
            .start_ear_glimpse(Channel::Master, 0, "Herinnering");
        let AudioCommand::Glimpse { token, cue, .. } = ui.audio.try_recv().unwrap() else {
            panic!("missing insert comparison")
        };
        assert_eq!(cue, Some(4.0));
        assert!(ui.studio.running);
        ui.studio.ear_finished(token);
        assert!(!ui.studio.running);
        assert_eq!(ui.studio.position.beat, 4.0);

        ui.studio
            .start_ear_preview("Spiegelbeeld", base.project.clone(), 2.0);
        let tag = ui.studio.audition.ear.as_ref().unwrap().token;
        ui.studio.panic_silence();
        ui.studio
            .ear_prepared(tag, Ok(Box::new(base.project.clone())));
        assert!(ui.studio.audition.owner().is_none());
        assert!(!ui.studio.running);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &base));
    }

    #[test]
    fn anchored_ear_drops_stale_worker_results_without_moving_transport() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let render = || {
            let mut take = nada_core::live::PreparedTake::default();
            take.append(&frames()).unwrap();
            Ok(crate::project_io::EarPair {
                frames: Arc::new(take),
                before_len: 240,
            })
        };
        let start = |studio: &mut Studio| {
            studio.start_ear_preview("Houd de zin even in", base.project.clone(), 0.);
            studio.audition.ear.as_ref().unwrap().token
        };
        let old = start(&mut ui.studio);
        let fresh = start(&mut ui.studio);
        ui.studio.play_ear_pair(old, render());
        assert!(
            !ui.audio
                .try_iter()
                .any(|c| matches!(c, AudioCommand::AuditionPair(..)))
        );
        ui.studio.play_ear_pair(fresh, render());
        assert!(
            ui.audio
                .try_iter()
                .any(|c| matches!(c,AudioCommand::AuditionPair(tag,_) if tag==fresh))
        );
        ui.studio.panic_silence();
        assert!(
            ui.audio
                .try_iter()
                .any(|c| matches!(c,AudioCommand::CancelPair(tag) if tag==fresh))
        );
        let old = start(&mut ui.studio);
        ui.studio.doc = Some(Arc::new(base.with_project(Project::default())));
        ui.studio.play_ear_pair(old, render());
        assert!(ui.studio.audition.owner().is_none());
        assert!(!ui.studio.running);
        assert!(
            !ui.audio
                .try_iter()
                .any(|c| matches!(c, AudioCommand::AuditionPair(..)))
        );
    }

    #[test]
    fn compositional_ear_plays_the_same_cue_before_and_after_then_restores() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        ui.studio.cue = 3.0;
        let mut candidate = base.project.clone();
        candidate.master.gain_db = -3.;
        ui.studio
            .start_ear_preview("Spiegelbeeld", candidate.clone(), 6.0);
        let tag = ui.studio.audition.ear.as_ref().unwrap().token;
        ui.studio.ear_prepared(tag, Ok(Box::new(candidate.clone())));
        assert!(ui.studio.running);
        assert_eq!(ui.studio.position.beat, 6.0);
        ui.studio.position.output_frame += u64::from(SAMPLE_RATE) * 3 / 4;
        ui.studio.advance_ear_preview();
        assert!(ui.commands.try_iter().any(|cmd| matches!(cmd, Command::EarBarrier(t, c) if t == tag && matches!(*c, Command::Preview(ref d, ref p) if Arc::ptr_eq(d, &base) && **p == candidate))));
        ui.studio.ear_installed(tag, Ok(()));
        assert_eq!(ui.studio.position.beat, 6.0);
        ui.studio.position.output_frame += u64::from(SAMPLE_RATE) * 3 / 4;
        ui.studio.advance_ear_preview();
        assert!(
            ui.commands
                .try_iter()
                .any(|cmd| matches!(cmd, Command::Restore))
        );
        assert!(!ui.studio.running);
        assert_eq!(ui.studio.position.beat, 3.0);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &base));
    }

    #[test]
    fn compositional_ear_on_a_playing_proof_restores_its_heard_side() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let proposed = "tempo_bpm = 136";
        ui.studio.pending_change = Some(Box::new(PendingChange {
            dir: base.dir.clone(),
            original_text: base.text.clone(),
            proposed_text: proposed.into(),
            generated_files: vec![],
            diff: nada_agent::ProjectDiff::between(&base.text, proposed),
            wrote_full_project: false,
        }));
        ui.studio.hear_after = true;
        ui.studio.running = true;
        ui.studio
            .start_ear_preview("Vlechtwerk", base.project.clone(), 2.);
        let token = ui.studio.audition.ear.as_ref().unwrap().token;
        ui.studio
            .ear_prepared(token, Ok(Box::new(base.project.clone())));
        assert!(ui.commands.try_iter().any(|cmd| matches!(cmd, Command::EarBarrier(t, c) if t == token && matches!(*c, Command::Restore))));
        ui.studio.ear_installed(token, Ok(()));
        ui.studio.position.output_frame += EAR_PHRASE / 2;
        assert_eq!(ui.studio.ear_preview_phase("Vlechtwerk"), 0.25);
        assert_eq!(ui.studio.ear_preview_phase("Spiegelbeeld"), 0.0);
        ui.studio.position.output_frame += EAR_PHRASE / 2;
        ui.studio.advance_ear_preview();
        ui.studio.ear_installed(token, Ok(()));
        ui.studio.position.output_frame += EAR_PHRASE / 2;
        assert_eq!(ui.studio.ear_preview_phase("Vlechtwerk"), 0.75);
        ui.studio.stop_all_auditions();
        assert!(ui.studio.running && ui.studio.hear_after);
        assert!(
            ui.commands.try_iter().any(
                |cmd| matches!(cmd, Command::PreviewProposal(ref text, _) if text == proposed)
            )
        );
        assert_eq!(ui.studio.ear_preview_phase("Vlechtwerk"), 0.);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &base));
    }

    #[test]
    fn kweek_restores_the_selected_guide_baseline_and_stops_only_card_owned_transport() {
        for (pending, after, was_running) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, true, true),
        ] {
            let mut ui = TestUi::new();
            let doc = ui.open_empty_project();
            let proposed = "tempo_bpm = 123";
            ui.studio.pending_change = pending.then(|| {
                Box::new(PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    proposed_text: proposed.into(),
                    generated_files: vec![],
                    diff: nada_agent::ProjectDiff::between(&doc.text, proposed),
                    wrote_full_project: false,
                })
            });
            ui.studio.hear_after = after;
            ui.studio.running = was_running;
            let card = AuditionOwner::GuideCard("card".into());
            ui.studio.claim_audition(card.clone());
            ui.studio.play_guide_audition();
            if !was_running {
                assert!(matches!(ui.audio.try_recv(), Ok(AudioCommand::Play(true))));
            }

            ui.studio.claim_audition(AuditionOwner::Kweek);
            ui.studio.release_audition(&card);

            let command = ui.commands.try_recv().unwrap();
            if after {
                assert!(matches!(command, Command::PreviewProposal(text, _) if text == proposed));
            } else {
                assert!(matches!(command, Command::Restore));
            }
            assert!(ui.commands.try_recv().is_err());
            assert!(ui.studio.audition.is(&AuditionOwner::Kweek));
            assert_eq!(ui.studio.running, was_running);
            assert_eq!(ui.studio.hear_after, after);
            assert_eq!(ui.studio.pending_change.is_some(), pending);
            assert_eq!(ui.studio.doc.as_ref().unwrap().text, doc.text);
            if !was_running {
                assert!(matches!(
                    ui.audio.try_recv(),
                    Ok(AudioCommand::CancelListen(_))
                ));
                assert!(matches!(ui.audio.try_recv(), Ok(AudioCommand::Play(false))));
            } else {
                assert!(ui.audio.try_recv().is_err());
            }
        }
    }

    #[test]
    fn space_stops_a_guide_card_and_restores_the_baseline_project() {
        use crate::{
            guide::{ChoiceStep, FocusKind},
            test_ui::{text_rect, text_rects},
        };
        use eframe::egui::{Event, Key, Modifiers};
        for was_running in [false, true] {
            let mut ui = TestUi::new();
            ui.size = eframe::egui::vec2(1280., 760.);
            let doc = ui.open_empty_project();
            ui.studio.main_mode = MainMode::Guide;
            ui.studio.guide.detour = Some((
                "Kadans".into(),
                String::new(),
                FocusKind::Choices(ChoiceStep::CadenceAndPauses),
            ));
            ui.studio.running = was_running;
            let frame = ui.draw(vec![]);
            ui.click(text_rect(&frame, "Proefluister").center());
            let frame = ui.draw(vec![]);
            text_rect(&frame, "▪ Stop");
            assert!(ui.studio.audition.guide_card().is_some());
            assert!(
                matches!(ui.commands.try_recv(), Ok(Command::Preview(base, candidate)) if Arc::ptr_eq(&base, &doc) && *candidate != doc.project)
            );
            ui.audio.try_iter().for_each(drop);
            let frame = ui.draw(vec![Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
            assert!(!ui.studio.running);
            assert!(ui.studio.audition.guide_card().is_none());
            assert!(text_rects(&frame, "▪ Stop").is_empty());
            assert!(matches!(ui.commands.try_recv(), Ok(Command::Restore)));
            assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
            assert_eq!(
                ui.audio
                    .try_iter()
                    .filter(|command| matches!(command, AudioCommand::Play(false)))
                    .count(),
                1,
            );
        }
    }

    #[test]
    fn keeping_a_guide_card_hands_its_playback_to_the_arrangement() {
        let mut ui = TestUi::new();
        ui.studio
            .claim_audition(AuditionOwner::GuideCard("card".into()));
        ui.studio.play_guide_audition();
        assert!(matches!(ui.audio.try_recv(), Ok(AudioCommand::Play(true))));

        ui.studio.replace_audition_project();

        assert!(ui.studio.running);
        assert!(ui.studio.audition.owner().is_none());
        assert!(ui.audio.try_recv().is_err());
        assert!(ui.commands.try_recv().is_err());
    }

    #[test]
    fn crafter_stops_start_sketch_and_kweek_before_starting_its_loop() {
        for previous in [AuditionOwner::StartSketch, AuditionOwner::Kweek] {
            let mut ui = TestUi::new();
            ui.studio.audition_oneshot(previous.clone(), frames());
            assert!(matches!(
                ui.audio.try_recv(),
                Ok(AudioCommand::Audition(Some(_)))
            ));

            ui.studio
                .audition_loop(AuditionOwner::GuideCrafter, frames());
            ui.studio.release_audition(&previous);

            assert!(matches!(
                ui.audio.try_recv(),
                Ok(AudioCommand::Audition(None))
            ));
            assert!(matches!(
                ui.audio.try_recv(),
                Ok(AudioCommand::AuditionLoop(_))
            ));
            assert!(ui.audio.try_recv().is_err());
            assert!(ui.studio.audition.is(&AuditionOwner::GuideCrafter));
        }
    }

    #[test]
    fn panic_mode_changes_and_transport_cut_active_auditions() {
        for transition in [
            Studio::panic_silence as fn(&mut Studio),
            |studio| studio.switch_main_mode(MainMode::Kweek),
            |studio| studio.play(true),
        ] {
            for owner in [
                AuditionOwner::StartSketch,
                AuditionOwner::GuideCard("card".into()),
                AuditionOwner::GuideCrafter,
                AuditionOwner::Kweek,
                AuditionOwner::Paint,
                AuditionOwner::Staging("take".into()),
                AuditionOwner::SoundLibrary,
                AuditionOwner::CountIn,
                AuditionOwner::PianoNote(60),
            ] {
                let mut ui = TestUi::new();
                match owner {
                    AuditionOwner::GuideCard(_) => {
                        ui.studio.claim_audition(owner.clone());
                        ui.studio.play_guide_audition();
                    }
                    AuditionOwner::PianoNote(pitch) => ui.studio.hear_note(pitch),
                    _ => ui.studio.audition_oneshot(owner.clone(), frames()),
                }
                assert!(ui.studio.audition.is(&owner));
                ui.audio.try_iter().for_each(drop);

                transition(&mut ui.studio);

                assert!(ui.studio.audition.owner().is_none(), "{owner:?}");
                assert!(ui.studio.audition.started().is_none(), "{owner:?}");
                match owner {
                    AuditionOwner::GuideCard(_) => {
                        assert!(matches!(ui.commands.try_recv(), Ok(Command::Restore)));
                    }
                    AuditionOwner::PianoNote(60) => {
                        assert!(matches!(
                            ui.audio.try_recv(),
                            Ok(AudioCommand::Key(60, None))
                        ));
                    }
                    _ => {
                        assert!(matches!(
                            ui.audio.try_recv(),
                            Ok(AudioCommand::Audition(None))
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn opening_and_recording_stop_auditions_before_starting_new_work() {
        let mut ui = TestUi::new();
        let path = std::path::PathBuf::from("another-project");
        ui.studio.audition_oneshot(AuditionOwner::Paint, frames());
        ui.audio.try_iter().for_each(drop);
        ui.studio.open_document(path.clone());
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Audition(None))
        ));
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Open(opened)) if opened == path));

        ui.studio.start_create_failed();
        ui.open_empty_project();
        ui.studio
            .audition_loop(AuditionOwner::GuideCrafter, frames());
        ui.audio.try_iter().for_each(drop);
        ui.studio.record(true);
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Audition(None))
        ));
        assert!(matches!(ui.audio.try_recv(), Ok(AudioCommand::Capture(..))));
        assert!(ui.studio.audition.owner().is_none());
    }
}
