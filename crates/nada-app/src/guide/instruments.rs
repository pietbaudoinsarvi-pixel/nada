use super::*;
use nada_core::masters_play::{
    build_reharmonized_progression, build_second_voice, melodic_source, reharmonize_under_note,
};

const HERKLEUR: &str = "Herkleur";
const DUET: &str = "Tweede Stem";

pub(super) struct Herkleur {
    anchor: usize,
    xy: [f64; 2],
    mirror: bool,
    long_bend: bool,
    stops: Vec<(f64, f64)>,
}

impl Default for Herkleur {
    fn default() -> Self {
        Self {
            anchor: 0,
            xy: [0.5, 0.26],
            mirror: false,
            long_bend: false,
            stops: Vec::new(),
        }
    }
}

pub(super) struct Duet {
    height: f32,
    suspension: f32,
    air: f32,
}

impl Default for Duet {
    fn default() -> Self {
        Self {
            height: 0.64,
            suspension: 0.52,
            air: 0.38,
        }
    }
}

impl Studio {
    pub(crate) fn stage_master_change(
        &mut self,
        doc: &Arc<Document>,
        candidate: Project,
        beat: f64,
    ) -> Result<(), String> {
        if candidate == doc.project {
            return Ok(());
        }
        let proposed_text = crate::project_io::edited_text(doc, &candidate)?;
        self.install_master_change(
            Box::new(PendingChange {
                dir: doc.dir.clone(),
                original_text: doc.text.clone(),
                diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                proposed_text,
                generated_files: vec![],
                wrote_full_project: false,
            }),
            beat,
        )
    }

    pub(crate) fn install_master_change(
        &mut self,
        change: Box<PendingChange>,
        beat: f64,
    ) -> Result<(), String> {
        if self.pending_change.is_some() || self.pending || self.voice_mic.busy() {
            change.discard();
            return Err("Rond je huidige opname of proef af en probeer opnieuw.".into());
        }
        if self
            .doc
            .as_ref()
            .is_none_or(|doc| doc.dir != change.dir || doc.text != change.original_text)
        {
            change.discard();
            return Err("Je stuk is intussen gewijzigd. Probeer opnieuw.".into());
        }
        self.stop_all_auditions();
        self.guide.proef = Some(GuideProef {
            text: change.proposed_text.clone(),
            beat,
            heard_before: false,
            module: self.guide.active_module.clone(),
        });
        self.pending_change = Some(change);
        self.keep_conflict = None;
        self.hear_change(true);
        Ok(())
    }

    pub(super) fn guide_herkleur(&mut self, ui: &mut Ui, doc: &Arc<Document>, key: &str) {
        let hearing = self.audition.guide_card() == Some(HERKLEUR);
        let can_stage = !self.pending && self.pending_change.is_none() && !self.voice_mic.busy();
        let state = &mut self.guide.herkleur;
        let (tonic, scale) = model::pitch_scale(key).unwrap_or((0, &[0, 2, 4, 5, 7, 9, 11]));
        let anchor = |index| 60 + tonic + scale[index];
        let bent = state.long_bend;
        let before =
            reharmonize_under_note(anchor(state.anchor), state.xy[0], state.xy[1], state.mirror);
        let mut hear = false;
        let mut stage = false;
        theme::titanium_panel(ui, |ui| {
            ui.label(strong("Herkleur · Eén noot, duizend akkoorden", 15.));
            ui.add_enabled_ui(!self.voice_mic.busy(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for index in 0..6 {
                        let name = model::pitch_name(anchor(index));
                        let cap = Keycap::selectable(index == state.anchor, name.trim_end_matches(char::is_numeric))
                            .small()
                            .min_size(vec2(32., 24.));
                        if ui.add(cap).clicked() {
                            state.anchor = index;
                            hear = true;
                        }
                    }
                    if ui.add(Keycap::selectable(state.mirror, "Spiegel").small())
                        .on_hover_text("Klap de intervallen om rond je aangehouden noot")
                        .clicked()
                    {
                        state.mirror = !state.mirror;
                        hear = true;
                    }
                    if ui.add(Keycap::selectable(state.long_bend, "Lange bend").small())
                        .on_hover_text("Laat de bamboefluit langzaam in de aangehouden noot glijden")
                        .clicked()
                    {
                        state.long_bend = !state.long_bend;
                        hear = true;
                    }
                });
                let response = theme::harmony_compass(ui, &mut state.xy, hearing);
                hear |= response.clicked() || response.changed();
                let chord = reharmonize_under_note(anchor(state.anchor), state.xy[0], state.xy[1], state.mirror);
                ui.horizontal(|ui| {
                    ui.label(strong(chord.symbol.replace('♭', "b").replace('♯', "#"), 14.).color(GOLD));
                    ui.label(small(chord.label_nl).color(BONE));
                });
                ui.horizontal_wrapped(|ui| {
                    for (index, stop) in state.stops.iter().enumerate() {
                        let selected = state.xy == [stop.0, stop.1];
                        if ui.add(Keycap::selectable(selected, format!("Stop {}", index + 1)).small()).clicked() {
                            state.xy = [stop.0, stop.1];
                            hear = true;
                        }
                    }
                    if ui.add_enabled(state.stops.len() < 8, Keycap::new("+ Voeg stop toe").small()).clicked() {
                        state.stops.push((state.xy[0], state.xy[1]));
                    }
                    if ui.add_enabled(!state.stops.is_empty(), Keycap::new("Wis").small()).clicked() {
                        state.stops.clear();
                    }
                    stage = ui.add_enabled(can_stage, Keycap::new("Zet voortgang in mijn stuk").small().accent(GOLD))
                        .on_hover_text("Proefluister je stops. Zonder stops krijgt de aangehouden noot vier verschillende kleuren.")
                        .clicked();
                });
            });
        });

        let pitch = anchor(state.anchor);
        let current = reharmonize_under_note(pitch, state.xy[0], state.xy[1], state.mirror);
        if stage {
            let mut project = doc.project.clone();
            let track = build_reharmonized_progression(
                &mut project,
                pitch,
                &state.stops,
                state.mirror,
                state.long_bend,
            );
            if track.is_empty() {
                self.error("Deze voortgang past niet in je stuk.");
                return;
            }
            self.mark_guide_step(&mut project, HERKLEUR);
            self.offer_master_change(doc, project, 0., "Je voortgang staat klaar in PROEF.");
        } else if hear && (!hearing || before.notes != current.notes || bent != state.long_bend) {
            let mut project = Project {
                tempo_bpm: doc.project.tempo_bpm,
                key: key.to_owned(),
                ..Project::default()
            };
            let stops = [(state.xy[0], state.xy[1])];
            if !build_reharmonized_progression(
                &mut project,
                pitch,
                &stops,
                state.mirror,
                state.long_bend,
            )
            .is_empty()
            {
                self.seek(0.);
                self.start_guide_audition(doc, HERKLEUR, project);
            }
        }
    }

    pub(super) fn guide_duet(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let hearing = self.audition.guide_card() == Some(DUET);
        let can_stage = !self.pending && self.pending_change.is_none();
        let state = &mut self.guide.duet;
        let (mut preview, mut stage, mut changed) = (false, false, false);
        theme::titanium_panel(ui, |ui| {
            ui.label(strong("Tweede Stem", 15.));
            ui.add_enabled_ui(!self.voice_mic.busy(), |ui| {
                let width = ui.available_width();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.;
                    ui.vertical(|ui| {
                        ui.label(label("Hoogte"));
                        ui.horizontal(|ui| {
                            ui.label(small("Onderstem"));
                            changed |= theme::titanium_fader(
                                ui,
                                "duet_height",
                                &mut state.height,
                                (0.25 * width).clamp(106., 250.),
                                "Hoogte",
                            )
                            .changed();
                            ui.label(small("Bovenstem"));
                        });
                    });
                    ui.vertical(|ui| {
                        ui.label(label("Suspensie-spanning"));
                        changed |= theme::titanium_fader(
                            ui,
                            "duet_suspension",
                            &mut state.suspension,
                            (0.18 * width).clamp(96., 210.),
                            "Suspensie-spanning",
                        )
                        .on_hover_text("Laat de vorige toon hangen voor de tweede stem mee beweegt")
                        .changed();
                    });
                    ui.vertical(|ui| {
                        ui.label(label("Lucht"));
                        ui.horizontal(|ui| {
                            ui.label(small("Kamer"));
                            changed |= theme::titanium_dial(
                                ui,
                                &mut state.air,
                                Duet::default().air,
                                "Lucht",
                            )
                            .changed();
                            ui.label(small("Kapel"));
                        });
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    preview = ui
                        .add(
                            Keycap::selectable(
                                hearing,
                                if hearing {
                                    "Stop duet"
                                } else {
                                    "Proefluister duet"
                                },
                            )
                            .small()
                            .led(GOLD),
                        )
                        .clicked();
                    stage = ui
                        .add_enabled(
                            can_stage,
                            Keycap::new("Zet duet in mijn stuk").small().accent(GOLD),
                        )
                        .clicked();
                });
            });
        });
        if preview && hearing {
            self.stop_all_auditions();
        } else if stage || preview || (hearing && changed) {
            let mut project = doc.project.clone();
            let source = melodic_source(&project).map(str::to_owned);
            let voice = self.guide.voice_sound.as_deref();
            let result = build_second_voice(
                &mut project,
                source.as_deref(),
                f64::from(state.height),
                f64::from(state.suspension),
                f64::from(state.air),
                voice,
            );
            match result {
                Ok(track) => {
                    let beat = (first_beat(&project.tracks[&track]) - 0.15).max(0.);
                    if stage {
                        self.mark_guide_step(&mut project, DUET);
                        self.offer_master_change(
                            doc,
                            project,
                            beat,
                            "Je duet staat klaar in PROEF.",
                        );
                    } else {
                        // Hear the two lines together, even in a dense arrangement.
                        let lead = source.as_deref().or_else(|| melodic_source(&project));
                        let lead = lead.map(str::to_owned);
                        for (name, part) in &mut project.tracks {
                            part.solo = name == &track || Some(name) == lead.as_ref();
                            if part.solo {
                                part.mute = false;
                            }
                        }
                        self.seek(beat);
                        self.start_guide_audition(doc, DUET, project);
                    }
                }
                Err(error) => self.error(error),
            }
        }
    }

    pub(super) fn offer_master_change(
        &mut self,
        doc: &Arc<Document>,
        project: Project,
        beat: f64,
        status: &str,
    ) {
        match self.stage_master_change(doc, project, beat) {
            Ok(()) => self.notice(status),
            Err(error) => self.error(error),
        }
    }
}

pub(super) fn first_beat(track: &nada_core::project::Track) -> f64 {
    track
        .clips
        .iter()
        .map(|clip| {
            let start = model::clip_range(clip).0;
            if let Clip::Notes(clip) = clip
                && let Ok(notes) = nada_core::project::parse_tuned_notes(&clip.notes)
                && let Some(onset) = notes
                    .iter()
                    .map(|note| note.start_beats)
                    .min_by(f64::total_cmp)
            {
                return start + onset;
            }
            start
        })
        .min_by(f64::total_cmp)
        .unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};

    fn guide(workform: nada_core::PlanWorkform) -> (TestUi, Arc<Document>) {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let doc = ui.open_empty_project();
        ui.studio.switch_main_mode(MainMode::Guide);
        ui.studio.open_guide_module(nada_agent::GuideModule {
            workform,
            role: None,
            offer: None,
        });
        (ui, doc)
    }

    fn click(ui: &mut TestUi, label: &str) {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, label).center());
    }

    #[test]
    fn compass_and_spiegel_audition_different_voicings_before_staging_stops() {
        let (mut ui, doc) = guide(nada_core::PlanWorkform::Chords);
        let frame = ui.draw(vec![]);
        text_rect(&frame, "Herkleur · Eén noot, duizend akkoorden");
        let dark = text_rect(&frame, "Donker / Spiegel").center();
        let light = text_rect(&frame, "Lydisch / Licht").center();
        ui.click(egui::pos2(light.x - 145., light.y + 21.));
        let audition = |ui: &TestUi| {
            ui.commands
                .try_iter()
                .find_map(|command| match command {
                    Command::Preview(_, project) => Some(project),
                    _ => None,
                })
                .expect("play through the Guide engine")
        };
        let original = audition(&ui);
        assert!(ui.studio.pending_change.is_none());
        click(&mut ui, "+ Voeg stop toe");
        click(&mut ui, "Spiegel");
        let reflected = audition(&ui);
        assert_ne!(original, reflected);
        ui.click(egui::pos2(dark.x + 145., dark.y - 21.));
        click(&mut ui, "+ Voeg stop toe");
        click(&mut ui, "Lange bend");
        click(&mut ui, "Zet voortgang in mijn stuk");
        let pending = ui.studio.pending_change.as_ref().unwrap();
        let proposed = Project::parse(&pending.proposed_text).unwrap();
        assert_eq!(proposed.tracks.len(), 2);
        assert_eq!(pending.original_text, doc.text);
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, doc.text);
        let frame = ui.draw(vec![]);
        text_rect(&frame, "PROEF");
        text_rect(&frame, "Stop 2");
        click(&mut ui, "Zet in mijn stuk");
        assert!(ui.studio.pending_change.is_some());
        assert!(!ui.studio.can_keep_proef());
        click(&mut ui, "Voor");
        assert!(ui.studio.can_keep_proef());
        assert!(!ui.studio.hear_after);
        click(&mut ui, "Na");
        assert!(ui.studio.hear_after);
    }

    #[test]
    fn duet_dial_changes_the_preview_and_duet_stays_in_proef() {
        let (mut ui, doc) = guide(nada_core::PlanWorkform::Voice);
        let frame = ui.draw(vec![]);
        for label in [
            "Houd grondtoon aan",
            "Tweede Stem",
            "Onderstem",
            "Bovenstem",
            "Suspensie-spanning",
            "Lucht",
        ] {
            text_rect(&frame, label);
        }
        click(&mut ui, "Proefluister duet");
        let audition = |ui: &TestUi| {
            ui.commands
                .try_iter()
                .find_map(|command| match command {
                    Command::Preview(_, project) => {
                        let track = &project.tracks["tweede_stem"];
                        Some(track.fx[0].params["mix"].clone())
                    }
                    _ => None,
                })
                .expect("duet rehearsal")
        };
        let before = audition(&ui);
        let frame = ui.draw(vec![]);
        text_rect(&frame, "Stop duet");
        let room = text_rect(&frame, "Kamer").center();
        let chapel = text_rect(&frame, "Kapel").center();
        let dial = room.lerp(chapel, 0.5);
        let button = |pressed| egui::Event::PointerButton {
            pos: dial,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        ui.draw(vec![egui::Event::PointerMoved(dial)]);
        ui.draw(vec![button(true)]);
        ui.draw(vec![egui::Event::PointerMoved(dial - vec2(0., 32.))]);
        ui.draw(vec![button(false)]);
        assert_ne!(audition(&ui), before);
        click(&mut ui, "Zet duet in mijn stuk");
        let frame = ui.draw(vec![]);
        assert!(!text_rects(&frame, "PROEF").is_empty());
        let change = ui.studio.pending_change.as_ref().unwrap();
        let proposed = Project::parse(&change.proposed_text).unwrap();
        assert_eq!(proposed.tracks.len(), 2);
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, doc.project);
    }
}
