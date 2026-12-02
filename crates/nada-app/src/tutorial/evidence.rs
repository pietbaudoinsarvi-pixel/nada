use super::*;
use nada_core::project::{Clip, Track, parse_tuned_notes};

fn phrase(track: &Track, index: Option<usize>) -> Vec<nada_core::TunedNote> {
    match track.clips.get(index.unwrap_or(0)) {
        Some(Clip::Notes(line)) => parse_tuned_notes(&line.notes).unwrap_or_default(),
        _ => Vec::new(),
    }
}

impl Studio {
    pub(crate) fn tutorial_goal(&self) -> Option<StepGoal> {
        self.tutorial
            .run
            .as_ref()
            .map(|r| step_at(r.key, r.step).check)
    }

    pub(crate) fn tutorial_has_agent_proof(&self) -> bool {
        self.tutorial.run.as_ref().is_some_and(|r| r.proof_ready)
    }
    pub(crate) fn tutorial_voice_proof_matches(&self) -> bool {
        self.tutorial
            .run
            .as_ref()
            .and_then(|run| run.voice_proof.as_deref())
            .zip(self.pending_change.as_ref())
            .is_some_and(|(expected, change)| expected == change.proposed_text)
    }

    pub(crate) fn tutorial_vorm_proof_matches(&self) -> bool {
        self.tutorial
            .run
            .as_ref()
            .and_then(|run| run.vorm_proof.as_deref())
            .zip(self.pending_change.as_ref())
            .is_some_and(|(expected, change)| expected == change.proposed_text)
    }

    pub(crate) fn tutorial_vorm_proof_ready(
        &mut self,
        entry: Option<StepSnapshot>,
        shape: Option<nada_core::arranger::VormBoog>,
    ) {
        if entry.is_some()
            && self.tutorial_entry() == entry
            && self.tutorial_goal() == Some(StepGoal::Vormgever)
            && let Some(run) = &mut self.tutorial.run
        {
            run.vorm_proof = self
                .pending_change
                .as_ref()
                .filter(|_| shape == Some(nada_core::arranger::VormBoog::SamavedaKoor))
                .map(|change| change.proposed_text.clone());
        }
    }

    pub(crate) fn tutorial_listen_after(&mut self) -> Option<u64> {
        if self.tutorial_goal() != Some(StepGoal::Agent)
            || !self.tutorial_voice_proof_matches()
            || !self.can_keep_proef()
            || self.tutorial_input_stamp() != self.tutorial_entry()
        {
            return None;
        }
        let tag = crate::next_barrier_tag();
        self.tutorial.run.as_mut()?.listening_after = Some((tag, self.panic_generation));
        Some(tag)
    }

    pub(crate) fn tutorial_heard_after(&mut self, tag: u64) {
        if self.hear_after
            && self.tutorial_voice_proof_matches()
            && let Some(run) = &mut self.tutorial.run
            && run.listening_after == Some((tag, self.panic_generation))
        {
            run.listening_after = None;
            self.tutorial.record(StepGoal::Agent);
        }
    }

    pub(crate) fn tutorial_midi_on(&mut self, at: Instant) {
        if let Some(run) = &mut self.tutorial.run
            && at >= run.entered
        {
            run.last_activity = Instant::now();
            if self
                .track
                .as_ref()
                .is_some_and(|track| track.name() == "kala")
                && run.key.bead == JourneyId::Vuur
                && run.step == 0
                && run.key.level == JourneyLevel::Basis
            {
                self.tutorial.record(StepGoal::Play);
            }
        }
    }
    pub(crate) fn tutorial_orbit_started(&mut self) {
        if self.tutorial_goal() == Some(StepGoal::Orbit345)
            && let Some(run) = &mut self.tutorial.run
        {
            run.orbit_started = true;
        }
    }
    pub(crate) fn tutorial_orbit_tick(&mut self) {
        if self.tutorial.run.as_ref().is_some_and(|r| r.orbit_started)
            && self
                .kweek_orbit_glass()
                .is_some_and(|(_, bar, beat)| beat.is_some_and(|b| b >= bar))
            && self.place_journey_orbit()
        {
            self.tutorial.run.as_mut().unwrap().orbit_started = false;
            self.tutorial.record(StepGoal::Orbit345);
        }
    }
    pub(crate) fn tutorial_step_id(&self) -> Option<&'static str> {
        self.tutorial
            .run
            .as_ref()
            .map(|r| step_at(r.key, r.step).step_id)
    }

    pub(super) fn tutorial_enter_step(&mut self) {
        if let Some(run) = &mut self.tutorial.run {
            run.baseline = self.doc.clone();
            run.changed_once = false;
            run.proof_ready = false;
            run.vorm_proof = None;
            run.listening_after = None;
            run.scroll_requested = true;
            run.last_activity = Instant::now();
            run.entered = Instant::now();
            run.orbit_started = false;
            run.tuning_changed = false;
        }
        self.tutorial_sound_entry();
    }

    /// Take the input stamp before egui dispatches any widget or advances the coach.
    pub(crate) fn tutorial_input(&mut self, ctx: &Context) {
        if let Some(run) = &self.tutorial.run {
            let name = self
                .tutorial_track(step_at(run.key, run.step))
                .unwrap_or_default();
            ctx.data_mut(|d| {
                d.insert_temp(Id::unique("journey_track"), name.to_owned());
                d.insert_temp(
                    Id::unique("journey_selection"),
                    self.track.as_ref().map_or("", |t| t.name()).to_owned(),
                );
            });
        }
        let entry = self.tutorial_entry();
        let Some(run) = self.tutorial.run.as_mut() else {
            return;
        };
        let (pointer_start, pointer_held, key_start, active) = ctx.input(|i| {
            (
                i.pointer.any_pressed(),
                i.pointer.any_down(),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::PointerMoved(_)
                            | egui::Event::PointerButton { .. }
                            | egui::Event::MouseWheel { .. }
                            | egui::Event::Key { .. }
                    )
                }),
            )
        });
        if pointer_start || (key_start && !pointer_held) {
            self.tutorial.gesture = entry;
        }
        if active {
            run.last_activity = Instant::now();
        }
        if run.scroll_requested {
            let step = step_at(run.key, run.step);
            ctx.data_mut(|d| {
                d.insert_temp(scroll_id(), (step.target, step.track.to_owned()));
                if let Some(name) = d.get_temp::<String>(Id::unique("journey_track"))
                    && !name.is_empty()
                {
                    d.insert_temp(Id::unique("journey_scroll_track"), name);
                }
            });
            run.scroll_requested = false;
        }
    }

    pub(crate) fn tutorial_play_request(&mut self, entry: Option<StepSnapshot>) {
        if let Some(run) = &mut self.tutorial.run
            && entry == Some(run.entry)
            && step_at(run.key, run.step).check == StepGoal::Play
        {
            run.changed_once = true;
        }
    }

    pub(crate) fn tutorial_position(&mut self, position: &crate::audio::Position) {
        let Some(run) = &mut self.tutorial.run else {
            return;
        };
        if !self.running || run.confirmed.is_some() {
            return;
        }
        let goal = step_at(run.key, run.step).check;
        let Some(doc) = &self.doc else { return };
        if !position.master_audible(&doc.project) {
            return;
        }
        let sounding = |name: &str| {
            position
                .track_names
                .iter()
                .position(|n| n == name)
                .and_then(|i| position.tracks.get(i))
                .is_some_and(|p| p[0].max(p[1]) > 0.0003)
        };
        let heard = match goal {
            StepGoal::Play if run.changed_once => match run.key.bead {
                JourneyId::Stem => router::voice_track(&doc.project).is_some_and(sounding),
                JourneyId::Vuur => sounding("kala") && position.beat < 1.,
                _ => false,
            },
            StepGoal::RootArrival => {
                (11. ..12.5).contains(&position.beat) && sounding("vloeibare_snaar")
            }
            StepGoal::ReineKlank
                if run.tuning_changed
                    && !self.pending
                    && (0.75..4.).contains(&position.beat)
                    && sounding("bamboefluit")
                    && sounding("vloeibare_snaar") =>
            {
                if !crate::reine_klank(&doc.project) {
                    run.changed_once = true;
                    false
                } else {
                    run.changed_once
                }
            }
            _ => false,
        };
        if heard {
            self.tutorial.record(goal);
        }
    }

    pub(crate) fn tutorial_edit(&mut self, before: &Project, after: &Project) {
        let Some(run) = self.tutorial.run.as_ref() else {
            return;
        };
        if self
            .tutorial
            .gesture
            .is_some_and(|stamp| stamp != run.entry)
        {
            return;
        }
        let spec = step_at(run.key, run.step);
        let baseline = run.baseline.as_ref().map_or(before, |d| &d.project);
        let name = self.tutorial_track(spec).unwrap_or_default();
        let a = before.tracks.get(name);
        let b = after.tracks.get(name);
        let toggled = match spec.check {
            StepGoal::DroneReturn => a.zip(b).is_some_and(|(x, y)| x.mute != y.mute),
            StepGoal::ListenReturn => before.listen_mode != after.listen_mode,

            _ => false,
        };
        if spec.check == StepGoal::ReineKlank && before.tuning != after.tuning && self.running {
            self.tutorial.run.as_mut().unwrap().tuning_changed = true;
            self.seek(0.75);
            return;
        }
        if spec.check == StepGoal::RootArrival {
            if after.tracks.iter().any(|(name, track)| {
                track.clips.iter().enumerate().any(|(i, clip)| {
                    let Some(old) = before.tracks.get(name) else {
                        return false;
                    };
                    if old.clips.get(i) == Some(clip) {
                        return false;
                    }
                    let Clip::Notes(line) = clip else {
                        return false;
                    };
                    let old = phrase(old, Some(i));
                    phrase(track, Some(i)).iter().any(|n| {
                        n.pitch % 12 == 9
                            && n.start_beats + line.start_beats >= 11.
                            && !old.contains(n)
                    })
                })
            }) {
                self.tutorial_action(StepGoal::RootArrival);
            }
            return;
        }
        if spec.evidence == EvidenceKind::Heard {
            return;
        }
        if spec.route == Route::Notes && self.clip != self.tutorial_clip(spec) {
            return;
        }
        let done = match spec.check {
            StepGoal::BassQuieter => baseline
                .tracks
                .get(name)
                .zip(b)
                .is_some_and(|(x, y)| y.gain_db <= x.gain_db - 3.),
            StepGoal::DroneReturn => {
                toggled
                    && run.changed_once
                    && b.zip(baseline.tracks.get(name))
                        .is_some_and(|(y, x)| y.mute == x.mute)
            }
            StepGoal::ListenReturn => {
                toggled && run.changed_once && after.listen_mode == baseline.listen_mode
            }

            StepGoal::LibrarySound => a
                .zip(b)
                .is_some_and(|(x, y)| x.instrument != y.instrument || x.clips != y.clips),
            StepGoal::ChoirMorph => a.zip(b).is_some_and(|(x, y)| {
                x.instrument
                    .as_ref()
                    .zip(y.instrument.as_ref())
                    .is_some_and(|(x, y)| {
                        y.kind == "chimera"
                            && ["morph_x", "morph_y"]
                                .iter()
                                .any(|p| x.params.get(*p) != y.params.get(*p))
                    })
            }),
            StepGoal::FieldMove => after.tracks.iter().any(|(n, y)| {
                before
                    .tracks
                    .get(n)
                    .is_some_and(|x| (x.field_x, x.field_y) != (y.field_x, y.field_y))
            }),
            StepGoal::KlankveldLink => after.links.iter().any(|l| {
                l.from == "vloeibare_snaar"
                    && matches!(l.to.as_str(), "koor" | "tegenkoor")
                    && !before.links.contains(l)
            }),
            StepGoal::VoiceMemory => a
                .zip(b)
                .is_some_and(|(x, y)| x.fx != y.fx && y.fx.iter().any(|d| d.kind == "memory")),
            StepGoal::Prisma => a.zip(b).is_some_and(|(x, y)| {
                x.fx.iter().zip(&y.fx).any(|(x, y)| {
                    x.kind == "prism"
                        && y.kind == "prism"
                        && x.params.get("smear") != y.params.get("smear")
                })
            }),
            StepGoal::ThreeNotes => a.zip(b).is_some_and(|(x, y)| {
                y.clips.len() > x.clips.len() && phrase(y, Some(y.clips.len() - 1)).len() >= 3
            }),
            StepGoal::BendNote
            | StepGoal::LongNote
            | StepGoal::RemoveBeat
            | StepGoal::ShiftBeat
            | StepGoal::Ornament => a.zip(b).is_some_and(|(a, b)| {
                let a = phrase(a, self.clip);
                let b = phrase(b, self.clip);
                match spec.check {
                    StepGoal::BendNote => {
                        a.len() == b.len()
                            && a.iter()
                                .zip(&b)
                                .any(|(x, y)| (x.pitch, x.cents) != (y.pitch, y.cents))
                    }
                    StepGoal::LongNote => a
                        .last()
                        .zip(b.last())
                        .is_some_and(|(x, y)| y.length_beats > x.length_beats),
                    StepGoal::RemoveBeat => {
                        b.len() < a.len() || a.iter().zip(&b).any(|(x, y)| y.velocity < x.velocity)
                    }
                    StepGoal::ShiftBeat => {
                        a.len() == b.len()
                            && a.iter()
                                .zip(&b)
                                .any(|(x, y)| x.start_beats != y.start_beats)
                    }
                    _ => a.last().zip(b.last()).is_some_and(|(x, y)| {
                        x.ornament != y.ornament
                            && matches!(
                                y.ornament,
                                nada_core::samaveda::PitchOrnament::Karsana { .. }
                            )
                    }),
                }
            }),
            _ => false,
        };
        if toggled {
            self.tutorial.run.as_mut().unwrap().changed_once = true;
        }
        if done {
            self.tutorial_action(spec.check);
        }
    }

    pub(crate) fn tutorial_proof_ready(&mut self, entry: Option<StepSnapshot>, title: &str) {
        if entry.is_some()
            && self.tutorial_entry() == entry
            && let Some(run) = &mut self.tutorial.run
        {
            run.proof_ready = matches!(
                (step_at(run.key, run.step).check, title),
                (StepGoal::BalanceChoice, "Klankbalans") | (StepGoal::Voice, "Stemopname")
            );
        }
    }

    pub(crate) fn tutorial_proof_choice(
        &mut self,
        title: Option<&str>,
        kept: bool,
        own_voice: bool,
        one_tone: bool,
    ) {
        match (self.tutorial_goal(), title, kept) {
            (Some(StepGoal::Vormgever), Some("Vormgever"), true) if one_tone => {
                self.tutorial_action(StepGoal::Vormgever)
            }
            (Some(StepGoal::BalanceChoice), Some("Klankbalans"), _)
                if self.tutorial_has_agent_proof() =>
            {
                self.tutorial_action(StepGoal::BalanceChoice)
            }
            (Some(StepGoal::Voice), _, true) if self.tutorial_has_agent_proof() => {
                self.tutorial_action(StepGoal::Voice)
            }
            (Some(StepGoal::ProofChoice), _, _) if own_voice => {
                self.tutorial_action(StepGoal::ProofChoice)
            }
            (Some(StepGoal::Agent), _, _) if own_voice => {
                if let Some(run) = &mut self.tutorial.run {
                    run.confirmed = None;
                    run.proof_ready = false;
                    run.voice_proof = None;
                    run.listening_after = None;
                }
            }
            _ => {}
        }
    }
}

pub(super) fn scroll_id() -> Id {
    Id::unique("journey_scroll_to_control")
}
