use super::*;
use nada_core::samaveda::{ChantSchool, PitchOrnament};

const KEYS: [(&str, &str); 4] = [
    (
        "Op één adem omlaag",
        "Glijdt op één adem langs twee of drie lagere tonen.",
    ),
    (
        "Tril en laat los",
        "Laat de toon snel trillen en rustig uitklinken.",
    ),
    (
        "Wip op en veer terug",
        "Tikt een hogere toon aan en zwaait vloeiend terug.",
    ),
    (
        "Buig zacht weg",
        "Laat de toon aan het slot warm naar beneden buigen.",
    ),
];

impl Studio {
    pub(super) fn lens_voice_project(&self, title: &str) -> Option<Project> {
        let doc = self.doc.as_ref()?;
        let (track, index, _, cached) = self.selected_notes(doc)?;
        let mut next = doc.project.clone();
        let school = ChantSchool::from_project(&next);
        if let Some(school) = ChantSchool::ALL.into_iter().find(|s| s.label_nl() == title) {
            next.chant_school = Some(school.slug().into());
        } else {
            let i = KEYS.iter().position(|(label, _)| *label == title)?;
            let Clip::Notes(clip) = next.tracks.get_mut(track)?.clips.get_mut(index)? else {
                return None;
            };
            clip.notes = self.voiced_notes(doc, track, index, cached, school.ornaments()[i]);
        }
        Some(next)
    }

    fn voiced_notes(
        &self,
        doc: &Document,
        track: &str,
        index: usize,
        cached: &project_io::Notes,
        value: PitchOrnament,
    ) -> String {
        let mut ornaments = cached.ornaments.clone();
        ornaments.resize(cached.notes.len(), PitchOrnament::None);
        let Clip::Notes(clip) = &doc.project.tracks[track].clips[index] else {
            unreachable!()
        };
        let follow = doc.project.tracks[track].effective_shruti_follow() as f32;
        let resolver = nada_core::nada_yoga::ShrutiResolver::from_project(&doc.project);
        let mut previous = None;
        for (i, ornament) in ornaments.iter_mut().enumerate() {
            let note = cached.notes[i];
            let direction = nada_core::nada_yoga::MelodicDir::between(previous, note.pitch);
            previous = Some(note.pitch);
            if self.piano.selected.is_empty() || self.piano.selected.contains(&i) {
                let cents = cached.cents.get(i).copied().unwrap_or_default()
                    + resolver.cents_for(note.pitch, direction, follow);
                *ornament = value.in_raga(
                    &doc.project,
                    clip.start_beats + note.start_beats,
                    note.pitch,
                    cents,
                    follow,
                );
            }
        }
        crate::model::ornamented_text(&cached.notes, &cached.cents, &ornaments)
    }

    pub(super) fn voice_strip(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        track: &str,
        index: usize,
    ) {
        let cached = &doc.notes[track][index];
        let school = ChantSchool::from_project(&doc.project);
        let focus = self.piano.selected.first().copied().unwrap_or(0);
        let selected_curve = cached.ornaments.get(focus).copied().unwrap_or_default();
        let duration = cached.notes.get(focus).map_or(1., |n| {
            (n.length_beats * 60. / doc.project.tempo_bpm) as f32
        });
        let mut choice = None;
        let mut new_school = None;
        let mut preview = selected_curve;
        let targeted = |i| self.piano.selected.is_empty() || self.piano.selected.contains(&i);
        let all_of_kind = school.ornaments().map(|value| {
            (0..cached.notes.len()).filter(|&i| targeted(i)).all(|i| {
                std::mem::discriminant(&cached.ornaments.get(i).copied().unwrap_or_default())
                    == std::mem::discriminant(&value)
            })
        });
        titanium_strip(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.;
                let scope = ui.vertical(|ui| {
                    ui.label(strong("Adem & Versiering", 13.));
                    let (rect, response) = ui.allocate_exact_size(vec2(154., 36.), Sense::hover());
                    self.note_hover(&response, "Toonboog", "De paarse lijn volgt de toon van begin tot eind. Goud is de begintoon.", None);
                    rect
                }).inner;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4., 3.);
                    ui.horizontal_wrapped(|ui| {
                        for other in ChantSchool::ALL {
                            let key = ui.add(Keycap::selectable(other == school, other.label_nl()).led(GOLD));
                            self.note_lens_family(&key, other.label_nl(), other.help_nl(), "samaveda");
                            if key.clicked() && other != school {
                                new_school = Some(other);
                            }
                            if !self.info_view { key.on_hover_text(other.help_nl()); }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (((label, help), value), active) in KEYS.into_iter().zip(school.ornaments()).zip(all_of_kind) {
                            let key = ui.add(Keycap::selectable(active, label).led(NEON));
                            self.note_lens_family(&key, label, help, "samaveda");
                            if key.hovered() { preview = value; }
                            if key.clicked() { choice = Some(if active { PitchOrnament::None } else { value }); }
                            if !self.info_view { key.on_hover_text(help); }
                        }
                    });
                });
                let progress = self.running.then(|| {
                    let Clip::Notes(clip) = &doc.project.tracks[track].clips[index] else { return None };
                    let beat = self.position.beat - clip.start_beats;
                    if !(0. ..clip.length_beats).contains(&beat) { return None; }
                    let beat = clip.loop_beats.map_or(beat, |period| beat.rem_euclid(period));
                    let note = cached.notes.get(focus)?;
                    let phase = (beat - note.start_beats) / note.length_beats;
                    (0. ..=1.).contains(&phase).then_some(phase as f32)
                }).flatten();
                paint_scope(ui, scope, preview, duration, school, progress);
            });
        });
        if choice.is_none() && new_school.is_none() {
            return;
        }
        let mut project = doc.project.clone();
        if let Some(other) = new_school {
            project.chant_school = Some(other.slug().into());
        }
        if let Some(value) = choice
            && let Clip::Notes(clip) = &mut project.tracks.get_mut(track).unwrap().clips[index]
        {
            clip.notes = self.voiced_notes(doc, track, index, cached, value);
        }
        self.piano_focus = true;
        self.edit(doc, project);
    }
}

fn paint_scope(
    ui: &Ui,
    rect: Rect,
    curve: PitchOrnament,
    duration: f32,
    school: ChantSchool,
    progress: Option<f32>,
) {
    let p = ui.painter_at(rect);
    p.rect(
        rect,
        4.,
        OBSIDIAN,
        Stroke::new(1., SOFT_LINE),
        StrokeKind::Inside,
    );
    let face = rect.shrink(4.);
    let samples: [f32; 121] = std::array::from_fn(|i| {
        curve
            .eval_cents(i as f32 * duration / 120., duration, school)
            .0
    });
    let lo = samples.iter().copied().fold(-4., f32::min);
    let hi = samples.iter().copied().fold(4., f32::max);
    let y = |v| face.bottom() - (v - lo) / (hi - lo) * face.height();
    let x = |u| face.left() + u * face.width();
    for i in 1..8 {
        p.vline(
            x(i as f32 / 8.),
            face.y_range(),
            Stroke::new(0.5, SOFT_LINE),
        );
    }
    p.hline(face.x_range(), y(0.), Stroke::new(1., GOLD));
    if curve.is_none() {
        return;
    }
    let points: Vec<_> = samples
        .iter()
        .enumerate()
        .map(|(i, &v)| pos2(x(i as f32 / 120.), y(v)))
        .collect();
    p.add(egui::Shape::line(
        points.clone(),
        Stroke::new(4., NEON_GLOW),
    ));
    p.add(egui::Shape::line(points, Stroke::new(1.5, NEON)));
    if let Some(u) = progress {
        p.circle_filled(
            pos2(x(u), y(curve.eval_cents(u * duration, duration, school).0)),
            2.,
            NEON_BRIGHT,
        );
    }
}
