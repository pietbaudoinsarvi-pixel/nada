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
    pub(super) fn guide_resonantieboog(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let active = crate::project_ascent(&doc.project);
        let mut selected = None;
        theme::titanium_panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(strong("Resonantie-boog", 13.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::gold_switch(ui, "Grondtoon", self.grondtoon_active())
                        .on_hover_text("Hoor de levende snaren onder je stuk.")
                        .clicked()
                    {
                        self.toggle_grondtoon();
                    }
                    ui.add_enabled_ui(self.pending_change.is_none(), |ui| {
                        self.reine_klank_switch(ui, doc);
                    });
                });
            });
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::hover());
            let width = rect.width() / AscentLevel::ALL.len() as f32;
            let x = |index: usize| rect.left() + (index as f32 + 0.5) * width;
            let y = rect.top() + 10.;
            let p = ui.painter_at(rect);
            p.rect_filled(rect.shrink(1.), 5., OBSIDIAN.gamma_multiply(0.67));
            for (thickness, color) in [(7., NEON_GLOW), (1.5, NEON)] {
                p.hline(x(0)..=x(6), y, Stroke::new(thickness, color));
            }
            let index_at = |pointer: egui::Pos2| {
                ((pointer.x - rect.left()) / width).floor().clamp(0., 6.) as usize
            };
            let mut shown = active;
            let stations = AscentLevel::ALL.map(|level| {
                let i = level as usize;
                let slot = Rect::from_center_size(
                    egui::pos2(x(i), rect.center().y),
                    vec2(width, rect.height()),
                );
                let response = ui
                    .interact(
                        slot,
                        ui.scope_id().with(("resonantie", i)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_text(level.subtitle_nl());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        active == level,
                        level.label_nl(),
                    )
                });
                if self.pending_change.is_none() {
                    if response.clicked() {
                        selected = Some(level);
                    }
                    if (response.dragged() || response.drag_stopped())
                        && let Some(pointer) = response.interact_pointer_pos()
                    {
                        shown = AscentLevel::ALL[index_at(pointer)];
                        if response.drag_stopped() {
                            selected = Some(shown);
                        }
                    }
                }
                (level, response)
            });
            for (level, response) in stations {
                let center = egui::pos2(x(level as usize), y);
                let on = shown == level;
                let hover = response.hovered() || response.has_focus();
                let tint = if on {
                    GOLD
                } else if hover {
                    NEON_BRIGHT
                } else {
                    NEON
                };
                p.circle_filled(
                    center,
                    8.5,
                    tint.gamma_multiply(if on { 0.28 } else { 0.13 }),
                );
                p.circle_filled(center + vec2(0., 1.), 5.2, OBSIDIAN);
                p.circle(
                    center,
                    4.3,
                    if on { GOLD } else { PANEL },
                    Stroke::new(1.1, tint),
                );
                if on {
                    p.circle_filled(center - vec2(0.9, 0.9), 1.3, BONE);
                }
                p.text(
                    center + vec2(0., 13.),
                    egui::Align2::CENTER_TOP,
                    level.label_nl(),
                    egui::FontId::proportional(if width > 86. { 11.5 } else { 10. }),
                    if on {
                        GOLD
                    } else if hover {
                        BONE
                    } else {
                        MUTED
                    },
                );
            }
        });
        if let Some(level) = selected {
            let mut project = doc.project.clone();
            crate::set_project_ascent(&mut project, level);
            if project != doc.project {
                self.edit(doc, project);
            }
        }
    }

    pub(super) fn guide_ademreis(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        use nada_core::nada_yoga::{SadhanaPhase, apply_sadhana_arc};
        let mut stage = false;
        theme::titanium_panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(strong("Adem-reis", 14.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    stage = ui
                        .add_enabled(
                            !self.pending
                                && self.pending_change.is_none()
                                && !self.voice_mic.busy(),
                            Keycap::new("Zet adem-reis in mijn stuk")
                                .accent(GOLD)
                                .small(),
                        )
                        .clicked();
                });
            });
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 41.), Sense::hover());
            let p = ui.painter_at(rect);
            let width = rect.width() / 4.;
            let points = SadhanaPhase::ALL.map(|phase| {
                let i = phase as usize;
                egui::pos2(
                    rect.left() + width * (i as f32 + 0.5),
                    rect.top() + [15., 10., 5., 15.][i],
                )
            });
            for (thickness, color) in [(7., NEON_GLOW), (1.3, NEON)] {
                p.add(egui::Shape::line(
                    points.to_vec(),
                    Stroke::new(thickness, color),
                ));
            }
            for (i, phase) in SadhanaPhase::ALL.into_iter().enumerate() {
                let point = points[i];
                let station = Rect::from_min_size(
                    egui::pos2(rect.left() + i as f32 * width, rect.top()),
                    vec2(width, rect.height()),
                );
                ui.interact(
                    station,
                    ui.scope_id().with(("adem-reis", i)),
                    Sense::hover(),
                )
                .on_hover_text(phase.help_nl());
                let accent = if i == 3 { GOLD } else { NEON_BRIGHT };
                p.circle_filled(point, 7., accent.gamma_multiply(0.24));
                p.circle(point, 3.8, OBSIDIAN, Stroke::new(1.3, accent));
                p.text(
                    egui::pos2(point.x, rect.bottom() - 3.),
                    egui::Align2::CENTER_BOTTOM,
                    phase.label_nl(),
                    egui::FontId::proportional(11.),
                    BONE,
                );
            }
        });
        if stage {
            let mut candidate = doc.project.clone();
            let start = candidate.ascent.unwrap_or(0.);
            apply_sadhana_arc(&mut candidate, start, start.max(0.5));
            if let Err(error) = self.stage_master_change(doc, candidate, 0.) {
                self.error(error);
            }
        }
    }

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
                        ui.label(label("Samenklank-spanning"));
                        changed |= theme::titanium_fader(
                            ui,
                            "duet_suspension",
                            &mut state.suspension,
                            (0.18 * width).clamp(96., 210.),
                            "Samenklank-spanning",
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

    #[test]
    fn resonantieboog_and_reine_klank_stage_a_listenable_ademreis() {
        use crate::library_ui::tests::{click, document, fixture_project, ui};
        use crate::test_ui::text_rect;

        let mut ui = ui();
        let source = fixture_project();
        let before = document(&mut ui, &source);
        ui.studio.switch_main_mode(MainMode::Guide);
        let frame = ui.draw(vec![]);
        let stations = AscentLevel::ALL.map(|level| text_rect(&frame, level.label_nl()));
        assert!(
            stations
                .windows(2)
                .all(|pair| pair[0].right() < pair[1].left())
        );
        let press = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let from = stations[0].center();
        let to = stations[4].center();
        ui.draw(vec![egui::Event::PointerMoved(from)]);
        ui.draw(vec![press(from, true)]);
        ui.draw(vec![egui::Event::PointerMoved(to)]);
        ui.draw(vec![press(to, false)]);
        let changed = &ui.studio.doc.as_ref().unwrap().project;
        assert_eq!(changed.ascent, Some(AscentLevel::OpenStem.unit()));
        assert_eq!(changed.raga.as_deref(), Some("yaman"));
        click(&mut ui, "Reine klank", 0. ..1280.);
        assert_eq!(
            ui.studio.doc.as_ref().unwrap().project.tuning.as_deref(),
            Some("22_shruti")
        );
        click(&mut ui, "Reine klank", 0. ..1280.);
        assert!(ui.studio.doc.as_ref().unwrap().project.tuning.is_none());

        // The worker has committed the station and tuning edits before another Proef.
        let mut tuned = source.clone();
        crate::set_project_ascent(&mut tuned, AscentLevel::OpenStem);
        let base = document(&mut ui, &tuned);
        ui.studio.pending = false;
        ui.studio.queued = false;
        click(&mut ui, "Opbouw", 0. ..1280.);
        let frame = ui.draw(vec![]);
        for phase in nada_core::nada_yoga::SadhanaPhase::ALL {
            assert!(text_rect(&frame, phase.label_nl()).bottom() < ui.size.y);
        }
        click(&mut ui, "Zet adem-reis in mijn stuk", 0. ..1280.);
        let proposed =
            Project::parse(&ui.studio.pending_change.as_ref().unwrap().proposed_text).unwrap();
        assert_eq!(proposed.sections.len(), 4);
        assert!(proposed.tide.iter().any(|point| point.snap));
        assert!(proposed.tracks.values().any(|track| {
            track
                .instrument
                .as_ref()
                .is_some_and(|d| d.kind == "tanpura")
        }));
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, base.text);
        assert!(!ui.studio.can_keep_proef());
        click(&mut ui, "Voor", 0. ..1280.);
        click(&mut ui, "Na", 0. ..1280.);
        click(&mut ui, "Zet in mijn stuk", 0. ..1280.);
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, proposed);
        assert!(ui.studio.pending_change.is_none());
        std::fs::remove_dir_all(&before.dir).unwrap();
        std::fs::remove_dir_all(&base.dir).unwrap();
    }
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
            "Samenklank-spanning",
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
