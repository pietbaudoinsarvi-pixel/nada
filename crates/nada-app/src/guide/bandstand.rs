//! Tactile arrangement controls. Every change goes through the shared audition bar.
use super::{instruments::first_beat, *};
use nada_core::masters_play::{
    apply_bandstand_dub_throw, apply_fuelle_tension, apply_pocket_tilt, build_antwoord_track,
};

#[derive(Clone)]
struct PocketState {
    original: Vec<Clip>,
    variants: Vec<(f64, Vec<Clip>)>,
}

impl PocketState {
    fn choice(&self, clips: &[Clip]) -> Option<f64> {
        if self.original == clips {
            return Some(0.);
        }
        self.variants
            .iter()
            .find_map(|(milliseconds, variant)| (variant == clips).then_some(*milliseconds))
    }
}

impl Studio {
    fn stage_bandstand(&mut self, doc: &Arc<Document>, project: Project, beat: f64, message: &str) {
        match self.stage_master_change(doc, project, beat) {
            Ok(()) => self.notice(message),
            Err(error) => self.error(error),
        }
    }

    pub(super) fn bandstand_role_controls(&mut self, ui: &mut Ui, doc: &Arc<Document>, name: &str) {
        let Some(track) = doc.project.tracks.get(name) else {
            return;
        };
        let level_id = ui.scope_id().with(("bandstand_level_value", name));
        let actual_level = ((track.gain_db + 60.) / 72.).clamp(0., 1.) as f32;
        let mut level = ui.data(|data| data.get_temp::<f32>(level_id).unwrap_or(actual_level));
        let pocket_id = ui.scope_id().with(("bandstand_pocket", &doc.dir, name));
        let pocket = ui
            .data(|data| data.get_temp::<Arc<PocketState>>(pocket_id))
            .filter(|known| known.choice(&track.clips).is_some());
        let choice = pocket
            .as_deref()
            .and_then(|state| state.choice(&track.clips))
            .unwrap_or(0.);
        let first = || first_beat(track);
        let muted = track.mute;
        let enabled = self.pending_change.is_none() && !self.pending && !self.voice_mic.busy();
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(small("Aanwezigheid"));
                let response = theme::titanium_fader(
                    ui,
                    ("bandstand_level", name),
                    &mut level,
                    90.,
                    "Aanwezigheid",
                );
                if response.dragged() {
                    ui.data_mut(|data| data.insert_temp(level_id, level));
                } else {
                    ui.data_mut(|data| data.remove::<f32>(level_id));
                }
                if response.drag_stopped() || (response.changed() && !response.dragged()) {
                    let mut candidate = doc.project.clone();
                    if let Some(track) = candidate.tracks.get_mut(name) {
                        track.gain_db = f64::from(level) * 72. - 60.;
                    }
                    self.stage_bandstand(
                        doc,
                        candidate,
                        first(),
                        "Aanwezigheid klaar om te beluisteren",
                    );
                }
                if ui
                    .add(Keycap::selectable(muted, if muted { "Gedempt" } else { "Demp" }).small())
                    .clicked()
                {
                    let mut candidate = doc.project.clone();
                    if let Some(track) = candidate.tracks.get_mut(name) {
                        track.mute = !muted;
                    }
                    self.stage_bandstand(
                        doc,
                        candidate,
                        first(),
                        "Demping klaar om te beluisteren",
                    );
                }
                ui.label(small("Pocket"));
                for (label, milliseconds) in [("Achter", 24.), ("Recht", 0.), ("Voor", -18.)] {
                    if ui
                        .add(Keycap::selectable(choice == milliseconds, label).small())
                        .clicked()
                        && choice != milliseconds
                    {
                        let mut candidate = doc.project.clone();
                        let mut pocket =
                            pocket.as_deref().cloned().unwrap_or_else(|| PocketState {
                                original: track.clips.clone(),
                                variants: vec![],
                            });
                        candidate
                            .tracks
                            .get_mut(name)
                            .unwrap()
                            .clips
                            .clone_from(&pocket.original);
                        match apply_pocket_tilt(&mut candidate, name, milliseconds) {
                            Ok(()) => {
                                let clips = candidate.tracks[name].clips.clone();
                                self.stage_bandstand(
                                    doc,
                                    candidate,
                                    first(),
                                    "Pocket klaar om te beluisteren",
                                );
                                if self.pending_change.is_some() && milliseconds != 0. {
                                    pocket.variants.retain(|(value, _)| *value != milliseconds);
                                    pocket.variants.push((milliseconds, clips));
                                    ui.data_mut(|data| {
                                        data.insert_temp(pocket_id, Arc::new(pocket))
                                    });
                                }
                            }
                            Err(error) => self.error(error),
                        }
                    }
                }
                if ui.small_keycap("Worp").clicked() {
                    let mut candidate = doc.project.clone();
                    match apply_bandstand_dub_throw(&mut candidate, name) {
                        Ok(message) => self.stage_bandstand(doc, candidate, first(), &message),
                        Err(error) => self.error(error),
                    }
                }
            })
        });
    }

    pub(super) fn bandstand_footer(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        adding_role: &mut bool,
    ) {
        let enabled = self.pending_change.is_none() && !self.pending && !self.voice_mic.busy();
        theme::titanium_strip(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(Keycap::selectable(*adding_role, "+ Voeg partij toe").small())
                        .clicked()
                    {
                        *adding_role = !*adding_role;
                    }
                    if ui.small_keycap("+ Antwoord-stoel").clicked() {
                        let mut candidate = doc.project.clone();
                        match build_antwoord_track(&mut candidate, None) {
                            Ok(track) => {
                                let beat = candidate.tracks.get(&track).map_or(0., first_beat);
                                self.stage_bandstand(
                                    doc,
                                    candidate,
                                    (beat - 0.75).max(0.),
                                    "Je antwoord-stoel staat klaar in PROEF.",
                                );
                            }
                            Err(error) => self.error(error),
                        }
                    }
                    ui.label(strong("El Fuelle", 13.));
                    ui.label(small("Spanningsbalg"));
                    let id = ui.scope_id().with(("bandstand_fuelle", &doc.dir));
                    let mut value = ui
                        .data(|data| data.get_temp(id))
                        .unwrap_or(doc.project.warp as f32);
                    let response = theme::titanium_fader(
                        ui,
                        "bandstand_fuelle",
                        &mut value,
                        150.,
                        "Spanningsbalg",
                    )
                    .on_hover_text(
                        "Open de balg voor een aanzwellende boog met een scherpe terugval",
                    );
                    if response.dragged() {
                        ui.data_mut(|data| data.insert_temp(id, value));
                    } else {
                        ui.data_mut(|data| data.remove::<f32>(id));
                    }
                    if response.drag_stopped() || (response.changed() && !response.dragged()) {
                        let mut candidate = doc.project.clone();
                        match apply_fuelle_tension(&mut candidate, f64::from(value)) {
                            Ok(()) => self.stage_bandstand(
                                doc,
                                candidate,
                                0.,
                                "Spanning klaar om te beluisteren",
                            ),
                            Err(error) => self.error(error),
                        }
                    }
                    self.mix_breath_keycap(ui, "Ademruimte in mix");
                })
            });
        });
        self.bandstand_kamerband(ui, doc);
    }

    fn bandstand_kamerband(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let id = ui.scope_id().with(("bandstand_kamerband", &doc.dir));
        let mut selected = ui.data(|data| data.get_temp::<RoomFeel>(id).unwrap_or_default());
        let enabled = self.can_offer_kamerband();
        theme::titanium_strip(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("Kamerband", 13.));
                for feel in RoomFeel::ALL {
                    let response = ui.add_enabled(
                        enabled,
                        Keycap::selectable(selected == feel, feel.label_nl())
                            .small()
                            .led(NEON_BRIGHT),
                    );
                    self.note_hover(&response, feel.label_nl(), feel.help_nl(), None);
                    if response.clicked() {
                        selected = feel;
                        ui.data_mut(|data| data.insert_temp(id, feel));
                    }
                    if !self.info_view {
                        response.on_hover_text(feel.help_nl());
                    }
                }
                if ui
                    .add_enabled(
                        enabled,
                        Keycap::new("Zet samen in ruimte")
                            .small()
                            .primary()
                            .accent(GOLD),
                    )
                    .on_hover_text("Luister in PROEF hoe de band samen klinkt.")
                    .clicked()
                {
                    self.offer_kamerband(ui.ctx(), selected);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};
    use nada_agent::GuideModule;
    use nada_core::PlanWorkform;

    #[test]
    fn bandstand_controls_stage_without_changing_document() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let name = model::add_track(
            &mut project,
            "Fluit",
            Some(model::device("bansuri", &Default::default())),
        );
        project
            .tracks
            .get_mut(&name)
            .unwrap()
            .clips
            .push(Clip::Notes(NoteClip {
                start_beats: 0.,
                length_beats: 4.,
                notes: "0 60 0.5 0.8\n2 64 0.5 0.8".into(),
                ..Default::default()
            }));
        let doc = Arc::new(base.with_committed(project.to_text().unwrap(), project));
        ui.studio.doc = Some(doc.clone());
        ui.studio.switch_main_mode(MainMode::Guide);
        ui.studio.open_guide_module(GuideModule {
            workform: PlanWorkform::Arrangement,
            role: None,
            offer: None,
        });
        let frame = ui.draw(vec![]);
        for label in [
            "Aanwezigheid",
            "Pocket",
            "Achter",
            "Recht",
            "Voor",
            "Worp",
            "+ Antwoord-stoel",
            "El Fuelle",
            "Spanningsbalg",
            "+ Voeg partij toe",
        ] {
            assert!(!text_rects(&frame, label).is_empty(), "missing {label}");
        }
        ui.click(text_rect(&frame, "Worp").center());
        let pending = ui.studio.pending_change.as_ref().expect("worp staged");
        assert_eq!(pending.original_text, doc.text);
        assert_ne!(pending.original_text, pending.proposed_text);
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, doc.text);
        assert!(pending.proposed_text.contains(&name));
        let before = pending.proposed_text.clone();
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "+ Antwoord-stoel").center());
        assert_eq!(
            ui.studio.pending_change.as_ref().unwrap().proposed_text,
            before
        );
        ui.studio.discard_change();
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "+ Antwoord-stoel").center());
        let answer = ui.studio.pending_change.as_ref().expect("answer staged");
        let proposed = Project::parse(&answer.proposed_text).unwrap();
        assert_eq!(proposed.tracks.len(), doc.project.tracks.len() + 1);
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, doc.text);
        ui.studio.discard_change();
        let frame = ui.draw(vec![]);
        let balg = text_rect(&frame, "Spanningsbalg").right_center();
        ui.click(balg + vec2(108., 0.));
        let change = ui.studio.pending_change.as_ref().expect("fuelle staged");
        let proposed = Project::parse(&change.proposed_text).unwrap();
        assert!(proposed.warp > 0.5);
        assert!(proposed.tide.iter().any(|point| point.snap));
        assert_eq!(ui.studio.doc.as_ref().unwrap().text, doc.text);
    }
}
