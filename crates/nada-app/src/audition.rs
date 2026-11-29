//! Ownership of temporary sound and arrangement previews.
use super::{AudioCommand, Instant, Studio};
use nada_core::{Frame, SAMPLE_RATE};
use std::{path::Path, sync::Arc, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AuditionOwner {
    StartInk,
    StartSketch,
    StartVoice,
    GuideCard(String),
    GuideCrafter,
    Kweek,
    Paint,
    Staging(String),
    SoundLibrary,
    CountIn,
    PianoNote(u8),
}

impl AuditionOwner {
    pub(crate) fn staging(path: &Path) -> Self {
        Self::Staging(path.to_string_lossy().into_owned())
    }
}

#[derive(Default)]
pub(crate) struct AuditionCoordinator {
    owner: Option<AuditionOwner>,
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

    fn begin(&mut self, duration: Option<Duration>) {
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
        self.audio(AudioCommand::AuditionLoop(frames));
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
            AuditionOwner::StartInk => self.cancel_start_ink(),
            AuditionOwner::StartSketch if end != AuditionEnd::Finished => {
                self.cancel_start_sketch()
            }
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
        if self.audition.is(&AuditionOwner::StartInk) && self.start_ink_held() {
            return;
        }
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
                assert!(matches!(command, Command::PreviewText(text) if text == proposed));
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
                AuditionOwner::StartInk,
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
    fn panic_during_a_start_ink_press_stays_silent_until_the_next_press() {
        use eframe::egui::{Event, Id, Modifiers, PointerButton};

        let mut ui = TestUi::new();
        ui.draw(vec![]);
        let pos = ui
            .ctx
            .read_response(Id::unique("start_ink"))
            .unwrap()
            .rect
            .center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        ui.draw(vec![Event::PointerMoved(pos)]);
        ui.draw(vec![button(true)]);
        assert!(ui.studio.audition.is(&AuditionOwner::StartInk));
        ui.audio.try_iter().for_each(drop);

        ui.studio.panic_silence();
        ui.draw(vec![]);
        ui.draw(vec![button(false)]);

        assert!(ui.studio.audition.owner().is_none());
        assert!(
            !ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::Audition(Some(_))))
        );

        ui.draw(vec![button(true)]);
        assert!(ui.studio.audition.is(&AuditionOwner::StartInk));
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
