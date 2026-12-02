//! Resolve a single next action against the actual open studio surfaces.
use super::*;
use crate::{Editor, View};

#[derive(Default)]
struct RouteState {
    foreign_modal: bool,
    proof: Option<SpotlightTarget>,
    wrong_mode: Option<SpotlightTarget>,
    wrong_view: Option<SpotlightTarget>,
    wrong_selection: Option<SpotlightTarget>,
    disclosure: Option<SpotlightTarget>,
}

fn resolve_next_spotlight(state: &RouteState, target: SpotlightTarget) -> SpotlightTarget {
    state
        .foreign_modal
        .then_some(SpotlightTarget::CloseModal)
        .or(state.proof)
        .or(state.wrong_mode)
        .or(state.wrong_view)
        .or(state.wrong_selection)
        .or(state.disclosure)
        .unwrap_or(target)
}

pub(super) fn project_supports_step(project: &Project, step: StepSpec) -> bool {
    if step.check == StepGoal::KlankveldLink {
        return project.tracks.contains_key("vloeibare_snaar")
            && ["koor", "tegenkoor"]
                .into_iter()
                .any(|name| project.tracks.contains_key(name));
    }
    let name = match step.track {
        "" => return true,
        "@voice" => voice_track(project),
        name => Some(name),
    };
    let Some(track) = name.and_then(|name| project.tracks.get(name)) else {
        return false;
    };
    match step.check {
        StepGoal::StarGlide | StepGoal::StarMirror | StepGoal::StarRing => track
            .instrument
            .as_ref()
            .is_some_and(|device| device.kind == "kantelglas"),
        StepGoal::ChoirMorph => track
            .instrument
            .as_ref()
            .is_some_and(|device| device.kind == "chimera"),
        StepGoal::Prisma => track.fx.iter().any(|device| device.kind == "prism"),
        StepGoal::BendNote | StepGoal::LongNote => track.clips.iter().any(is_notes),
        _ if step.route == Route::Notes => track.clips.first().is_some_and(is_notes),
        _ => true,
    }
}

fn is_notes(clip: &nada_core::project::Clip) -> bool {
    matches!(clip, nada_core::project::Clip::Notes(line) if !line.notes.trim().is_empty())
}

impl Studio {
    pub(in crate::tutorial) fn tutorial_route(
        &self,
        ctx: &Context,
        step: StepSpec,
    ) -> SpotlightTarget {
        use SpotlightTarget as T;
        let present = |target| registration(ctx, target).is_some();
        let wanted_mode = if matches!(step.route, Route::Rhythm | Route::Orbit) {
            MainMode::Kweek
        } else {
            MainMode::Studio
        };
        let playing_keys = step.check == StepGoal::ThreeNotes && self.organism_keys;
        let saved_keys = playing_keys
            && self.live_memory.recent_note_count(self.live_memory_now()) >= 3
            && present(T::KeyCapture);
        let route = if playing_keys && !saved_keys {
            Route::Notes
        } else {
            step.route
        };
        let view = match route {
            Route::Mixer => Some((View::Mixer, T::Mixer)),
            Route::Timeline | Route::Notes | Route::Rack | Route::Paint => {
                Some((View::Arrangement, T::Tijdlijn))
            }
            Route::Field => Some((View::Field, T::Klankveld)),
            _ => None,
        };
        let track = self.tutorial_track(step);
        let wrong_track =
            track.is_some_and(|wanted| self.track.as_ref().is_none_or(|t| t.name() != wanted));
        let clip_needed = route == Route::Notes && self.clip != self.tutorial_clip(step);
        let editor = match route {
            Route::Notes => Some((Editor::Notes, T::Noten)),
            Route::Rack => Some((Editor::Devices, T::Rack)),
            Route::Paint => Some((Editor::Paint, T::Paint)),
            _ => None,
        };
        let desired = match step.check {
            StepGoal::StarGlide if !self.journey_sound.glass_struck => T::Strike,
            StepGoal::Ornament if present(T::Fall) => T::Fall,
            StepGoal::PaintStroke if present(T::NewCanvas) => T::NewCanvas,
            StepGoal::Vormgever if present(T::Unison) => T::Unison,
            StepGoal::Kamerband if present(T::Forest) => T::Forest,
            StepGoal::LibrarySound if self.sounds_open && !present(T::LibraryApply) => {
                T::LibraryTab
            }
            StepGoal::MomentRecall if self.moments.active == Some(crate::MomentSlot::B) => {
                T::MomentA
            }
            StepGoal::Richting if !self.spatial_open => T::RichtingPuck,
            StepGoal::LensHear if !self.info_view => T::Info,
            StepGoal::HoldRelease if !self.kweek.rhythm_selected() => T::Ritme,
            StepGoal::Orbit34 | StepGoal::Orbit345 if !self.kweek.rhythm_selected() => T::Ritme,
            StepGoal::Orbit34 | StepGoal::Orbit345 if !self.kweek.orbit_visible() => {
                T::Tijdskristal
            }
            StepGoal::Orbit34 | StepGoal::Orbit345 if self.kweek.lesson_ratio_ready(step.check) => {
                T::OrbitPlay
            }
            StepGoal::Orbit34 | StepGoal::Orbit345 if present(T::OrbitChoice) => T::OrbitChoice,
            StepGoal::VoiceMemory if present(T::MemoryFx) => T::MemoryFx,
            StepGoal::LibrarySound if self.sounds_open => T::LibraryApply,
            StepGoal::KlankveldLink if self.field.link_mode => T::FieldNode,
            StepGoal::FieldMove if self.field.link_mode => T::FieldMoveMode,
            StepGoal::ThreeNotes if saved_keys => T::KeyCapture,
            StepGoal::ThreeNotes if playing_keys => T::PianoKeys,
            StepGoal::ProofChoice | StepGoal::Agent if self.pending_change.is_none() => {
                T::RequestProof
            }
            StepGoal::ReineKlank if !self.running => T::Play,
            _ => step.target,
        };
        let proof = self.pending_change.as_ref().map(|_| {
            let named = self.proef_summary().map(|s| s.title);
            match step.check {
                StepGoal::Vormgever
                    if named == Some("Vormgever") && self.tutorial_vorm_proof_matches() =>
                {
                    if self.can_keep_proef() {
                        T::ProofKeep
                    } else {
                        T::ProofBefore
                    }
                }
                StepGoal::Agent if self.tutorial_voice_proof_matches() => {
                    if self.can_keep_proef() {
                        T::ProofAfter
                    } else {
                        T::ProofBefore
                    }
                }
                StepGoal::Voice if self.tutorial_has_agent_proof() => {
                    if self.can_keep_proef() {
                        T::ProofKeep
                    } else {
                        T::ProofBefore
                    }
                }
                StepGoal::ProofChoice if self.tutorial_voice_proof_matches() => {
                    if self.can_keep_proef() {
                        T::ProofKeep
                    } else {
                        T::ProofBefore
                    }
                }
                StepGoal::BalanceChoice if named == Some("Klankbalans") => {
                    if self.can_keep_proef() {
                        T::ProofKeep
                    } else {
                        T::ProofBefore
                    }
                }
                _ => T::ProofChoice,
            }
        });
        let modal = ctx.memory(|m| m.top_modal_layer());
        let target_modal = modal
            .is_some_and(|layer| registration(ctx, desired).is_some_and(|(_, _, l)| l == layer));
        resolve_next_spotlight(
            &RouteState {
                foreign_modal: self.shortcuts_open
                    || self.studio_sound_lab
                    || self.dialog.is_some()
                    || self.export.is_some()
                    || self.settings
                    || (modal.is_some() && !target_modal)
                    || (self.spatial_open && step.check != StepGoal::Richting),
                proof,
                wrong_mode: (self.main_mode != wanted_mode).then_some(
                    if wanted_mode == MainMode::Studio {
                        T::Studio
                    } else {
                        T::Kweek
                    },
                ),
                wrong_view: view.filter(|(v, _)| *v != self.view).map(|(_, t)| t),
                wrong_selection: if wrong_track {
                    Some(if !present(T::TrackStrip) && self.view == View::Field {
                        T::Tijdlijn
                    } else {
                        T::TrackStrip
                    })
                } else if clip_needed {
                    Some(T::Clip)
                } else {
                    None
                },
                disclosure: editor.filter(|(e, _)| *e != self.editor).map(|(_, t)| t),
            },
            desired,
        )
    }

    pub(crate) fn tutorial_clip(&self, step: StepSpec) -> Option<usize> {
        let track = self
            .doc
            .as_ref()?
            .project
            .tracks
            .get(self.tutorial_track(step)?)?;
        if matches!(step.check, StepGoal::BendNote | StepGoal::LongNote) {
            track
                .clips
                .iter()
                .rposition(|clip| matches!(clip, nada_core::project::Clip::Notes(_)))
        } else {
            Some(0)
        }
    }

    pub(crate) fn take_tutorial_note_focus(
        &self,
        ui: &Ui,
        track: &str,
        clip: Option<usize>,
    ) -> Option<SpotlightTarget> {
        let run = self.tutorial.run.as_ref()?;
        let spec = step_at(run.key, run.step);
        if !matches!(
            spec.target,
            SpotlightTarget::NoteBody | SpotlightTarget::NoteTail
        ) || self.tutorial_track(spec) != Some(track)
            || self.tutorial_clip(spec) != clip
        {
            return None;
        }
        ui.ctx().data_mut(|d| {
            let (target, _) = d.get_temp::<(SpotlightTarget, String)>(scroll_id())?;
            if target != spec.target {
                return None;
            }
            d.remove::<(SpotlightTarget, String)>(scroll_id());
            Some(target)
        })
    }

    pub(crate) fn tutorial_clip_spot(&self, ui: &Ui, name: &str, index: usize, rect: Rect) {
        if let Some(run) = &self.tutorial.run
            && self.tutorial_clip(step_at(run.key, run.step)) == Some(index)
        {
            self.tutorial_track_spot(ui, name, SpotlightTarget::Clip, rect);
        }
    }

    pub(in crate::tutorial) fn tutorial_track(&self, step: StepSpec) -> Option<&str> {
        match step.track {
            "" => None,
            "@voice" => self.doc.as_ref().and_then(|d| voice_track(&d.project)),
            name => Some(name),
        }
    }

    pub(crate) fn tutorial_track_spot(
        &self,
        ui: &Ui,
        name: &str,
        target: SpotlightTarget,
        rect: Rect,
    ) {
        if let Some(run) = &self.tutorial.run
            && self.tutorial_track(step_at(run.key, run.step)) == Some(name)
        {
            spotlight(ui, target, rect);
        }
    }
}

pub(super) fn registration(ctx: &Context, target: SpotlightTarget) -> Option<(u64, Rect, LayerId)> {
    ctx.data(|d| d.get_temp::<(u64, Rect, LayerId)>(spot_id(target)))
        .filter(|(pass, _, _)| *pass == ctx.cumulative_pass_nr())
}

pub(super) fn voice_track(project: &Project) -> Option<&str> {
    nada_core::journey::journey_voice_track(project)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_recovery_exposes_the_next_action() {
        use SpotlightTarget::*;
        let mut state = RouteState {
            foreign_modal: true,
            proof: Some(ProofChoice),
            wrong_mode: Some(Studio),
            wrong_view: Some(Tijdlijn),
            wrong_selection: Some(TrackStrip),
            disclosure: Some(Rack),
        };
        assert_eq!(resolve_next_spotlight(&state, Prisma), CloseModal);
        state.foreign_modal = false;
        assert_eq!(resolve_next_spotlight(&state, Prisma), ProofChoice);
        state.proof = None;
        assert_eq!(resolve_next_spotlight(&state, Prisma), Studio);
        state.wrong_mode = None;
        assert_eq!(resolve_next_spotlight(&state, Prisma), Tijdlijn);
        state.wrong_view = None;
        assert_eq!(resolve_next_spotlight(&state, Prisma), TrackStrip);
        state.wrong_selection = None;
        assert_eq!(resolve_next_spotlight(&state, Prisma), Rack);
        state.disclosure = None;
        assert_eq!(resolve_next_spotlight(&state, Prisma), Prisma);
    }
}
