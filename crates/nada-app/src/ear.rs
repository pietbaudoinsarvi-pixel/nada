use crate::{Studio, model, theme::*};
use eframe::egui::{self, Key, Modifiers, Sense, Ui, vec2};
use nada_core::{
    Project,
    project::{Clip, NoteClip, parse_tuned_notes},
};
use std::fmt::Write as _;

#[derive(Clone, Copy)]
struct Tap {
    beat: f64,
    velocity: f64,
}

#[derive(Default)]
pub(crate) struct Ear {
    pub armed: bool,
    origin: Option<(f64, f64, f64)>,
    taps: Vec<Tap>,
}

impl Ear {
    fn tap(&mut self, time: f64, playhead: f64, tempo: f64, accent: bool) {
        let (first, _, beats_per_second) =
            *self
                .origin
                .get_or_insert((time, playhead.max(0.), tempo / 60.));
        let beat = (time - first).max(0.) * beats_per_second;
        if self.taps.last().is_none_or(|tap| beat > tap.beat) {
            self.taps.push(Tap {
                beat,
                velocity: if accent { 0.96 } else { 0.72 },
            });
        }
    }

    fn raise(&self, project: &mut Project, selected: Option<&str>) -> Option<String> {
        let (_, start, _) = self.origin?;
        let contour = selected
            .and_then(|name| project.tracks.get(name))
            .and_then(|track| {
                track
                    .clips
                    .iter()
                    .filter_map(|clip| match clip {
                        Clip::Notes(clip) => Some(clip),
                        Clip::Audio(_) => None,
                    })
                    .filter_map(|clip| {
                        let notes = parse_tuned_notes(&clip.notes).ok()?;
                        (!notes.is_empty()).then_some((clip, notes))
                    })
                    .min_by(|(a, _), (b, _)| {
                        let distance = |clip: &NoteClip| {
                            (clip.start_beats - start)
                                .max(start - clip.start_beats - clip.length_beats)
                                .max(0.)
                        };
                        distance(a).total_cmp(&distance(b))
                    })
                    .map(|(_, notes)| notes)
            })
            .unwrap_or_default();
        let mut notes = String::new();
        let mut end: f64 = 0.;
        for (i, tap) in self.taps.iter().enumerate() {
            let (pitch, cents) = if contour.is_empty() {
                let pitches = crate::organism_keys::piece_pitches(project, start + tap.beat);
                let pitch = pitches[0];
                (
                    pitch.note,
                    pitch.cents - pitch.static_shruti_cents(project, 1.0),
                )
            } else {
                let note = contour[i % contour.len()];
                (note.pitch, note.cents)
            };
            let length = self
                .taps
                .get(i + 1)
                .map_or(0.28, |next| (next.beat - tap.beat).clamp(0.025, 0.28));
            end = end.max(tap.beat + length);
            let _ = writeln!(
                notes,
                "{} {pitch}{cents:+.3}c {length} {}",
                tap.beat, tap.velocity
            );
        }
        Some(add_ear_track(
            project,
            NoteClip {
                start_beats: start,
                length_beats: end,
                notes,
                ..NoteClip::default()
            },
        ))
    }
}

pub(crate) fn add_ear_track(project: &mut Project, clip: NoteClip) -> String {
    let name = model::add_track(
        project,
        "Ear",
        Some(model::device("synth", &project.sounds)),
    );
    project
        .tracks
        .get_mut(&name)
        .unwrap()
        .clips
        .push(Clip::Notes(clip));
    name
}

impl Studio {
    pub(crate) fn ear_strip(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let arm = crate::glyphs::button(
                ui,
                crate::glyphs::Glyph::Ear,
                if self.ear.armed {
                    "Tik mee · T actief"
                } else {
                    "Tik mee (T)"
                },
                self.ear.armed,
                f32::from(!self.ear.taps.is_empty()),
            );
            self.note_hover(
                &arm,
                "Ear",
                "Vang het ritme of de melodie die je tussen de sporen hoort.",
                Some("T tikt. Shift+T geeft een accent."),
            );
            if arm.clicked() {
                self.ear.armed = !self.ear.armed;
            }
            self.voice_mic_button(
                ui,
                crate::voice_mic::VoiceTarget::EarHum,
                "Neurie",
                "Neurie en til op",
                "Neurie een lijn. Na het stoppen speelt Ear je inzetten en toonhoogtes als noten.",
            );
            let tap = ui.keycap("Tik");
            self.note_hover(
                &tap,
                "Tik",
                "Leg de inzet vast op de vrije tijdlijn. Houd Shift vast voor een accent.",
                Some("T"),
            );
            let key = if self.ear.armed && self.editor_keys(ui.ctx()) {
                ui.input_mut(|input| {
                    let mut accent = None;
                    input.events.retain(|event| {
                        if let egui::Event::Key {
                            key: Key::T,
                            pressed: true,
                            repeat,
                            modifiers,
                            ..
                        } = event
                            && (*modifiers == Modifiers::NONE || *modifiers == Modifiers::SHIFT)
                        {
                            if !repeat {
                                accent = Some(modifiers.shift);
                            }
                            return false;
                        }
                        true
                    });
                    accent
                })
            } else {
                None
            };
            let pointer_tap =
                tap.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
            let keyboard_tap = tap.clicked() && !tap.clicked_by(egui::PointerButton::Primary);
            if let Some(accent) = key
                .or_else(|| (pointer_tap || keyboard_tap).then(|| ui.input(|i| i.modifiers.shift)))
            {
                let tempo = self
                    .doc
                    .as_ref()
                    .map_or(Project::default().tempo_bpm, |doc| doc.project.tempo_bpm);
                let beat = if self.running {
                    self.position.beat
                } else {
                    self.kweek_audition_beat(tempo).unwrap_or(self.cue)
                };
                self.ear.tap(ui.input(|i| i.time), beat, tempo, accent);
            }
            if !self.ear.taps.is_empty() {
                let width = ui.available_width().clamp(55., 126.);
                let (rect, pulse) = ui.allocate_exact_size(vec2(width, 20.), Sense::hover());
                let last = self.ear.taps.last().unwrap().beat.max(2.);
                let painter = ui.painter_at(rect);
                painter.hline(rect.x_range(), rect.center().y, (1., LINE));
                for tap in &self.ear.taps {
                    let x = rect.left() + 3. + (width - 6.) * (tap.beat / last) as f32;
                    painter.circle_filled(
                        egui::pos2(x, rect.center().y),
                        if tap.velocity > 0.9 { 3.4 } else { 2. },
                        GOLD,
                    );
                }
                self.note_hover(
                    &pulse,
                    "Gevangen inzetten",
                    "De afstanden bewaren je menselijke timing. Een groter punt is een accent.",
                    None,
                );
            }
            let ready = !self.ear.taps.is_empty();
            let raise = ui.add_enabled(ready && !self.pending, Keycap::new("Til op"));
            self.note_hover(
                &raise,
                "Til op",
                "Zet de tikken als bewerkbare noten in je stuk, met de toonhoogtes van je partij.",
                None,
            );
            if raise.clicked() {
                let mut project = self
                    .doc
                    .as_ref()
                    .map_or_else(Project::default, |doc| doc.project.clone());
                let selected = match &self.track {
                    Some(model::Channel::Track(name)) => Some(name.as_str()),
                    _ => None,
                };
                if let Some(track) = self.ear.raise(&mut project, selected)
                    && self.keep_kweek_project(project)
                {
                    if self.doc.is_some() {
                        self.select(model::Channel::Track(track), Some(0));
                    }
                    self.clear_ear_taps();
                }
            }
            if ready && ui.link("Wis").clicked() {
                self.clear_ear_taps();
            }
        });
    }

    fn clear_ear_taps(&mut self) {
        self.ear.taps.clear();
        self.ear.origin = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect};

    #[test]
    fn raising_ear_in_default_kweek_renders_before_the_edit_is_reloaded() {
        let mut ui = TestUi::new();
        let original = ui.open_empty_project();
        ui.studio.main_mode = crate::MainMode::Kweek;
        ui.studio.ear.tap(1., 0., original.project.tempo_bpm, false);
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Til op").center());

        assert!(ui.studio.pending);
        assert_eq!(ui.studio.track, Some(model::Channel::Track("Ear".into())));
        assert!(
            ui.studio
                .doc
                .as_ref()
                .unwrap()
                .project
                .tracks
                .contains_key("Ear")
        );
        assert!(ui.commands.try_iter().any(|command| matches!(
            command, crate::Command::Edit(_, project) if project.tracks.contains_key("Ear")
        )));
    }

    #[test]
    fn raise_keeps_relative_beats_and_accents_in_an_editable_clip() {
        let mut project = Project {
            tempo_bpm: 96.,
            key: "D minor".into(),
            ..Project::default()
        };
        let mut ear = Ear::default();
        for (time, accent) in [(10., false), (10.25, true), (11., false)] {
            ear.tap(time, 4., project.tempo_bpm, accent);
        }
        let track = ear.raise(&mut project, None).unwrap();
        project.validate().unwrap();
        let Clip::Notes(clip) = &project.tracks[&track].clips[0] else {
            panic!("expected notes")
        };
        assert_eq!(clip.start_beats, 4.);
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(
            notes.iter().map(|n| n.start_beats).collect::<Vec<_>>(),
            [0., 0.4, 1.6]
        );
        assert_eq!(notes[1].velocity, 0.96);
        assert!(notes.iter().all(|n| n.pitch == 62));
    }
}
