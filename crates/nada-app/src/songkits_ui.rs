//! `Zielen` · Artist / style neural DNA blender UI for both Studio modal & Guide mode.
//!
//! Zero unsupported Unicode glyphs (only Lato-verified characters) and dark-surface contrast safe.

use super::*;
use crate::obsidian_page::sculptor::ziel_title;
use eframe::egui::{Align, Frame, Layout, RichText, ScrollArea, Stroke, Ui, vec2};
use nada_core::songkits::{
    InfluenceLayers, SongKitBlendOptions, SongKitId, blend_essences, blend_songkits_with_options,
    blind_alchemy_slots, curated_blends, drape_songkit_essence, mutate_project_parallel_universe,
    profile,
};

pub struct SongKitsState {
    pub slots: Vec<(SongKitId, InfluenceLayers)>,
    pub auto_field_warp: bool,
    pub weirdness: f64,
    pub own_sound_dna: Option<String>,
    pub osho_threshold: bool,
    pub alchemy_salt: u64,
    pub last_message: Option<String>,
    essence_strength: f64,
    kweek_essence: SongKitId,
}

impl Default for SongKitsState {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            auto_field_warp: true,
            weirdness: 0.45,
            own_sound_dna: None,
            osho_threshold: true,
            alchemy_salt: crate::vibes::fresh_salt(),
            last_message: None,
            essence_strength: 0.65,
            kweek_essence: SongKitId::CannonsHurricane,
        }
    }
}

fn kit_color(id: SongKitId) -> (&'static str, &'static str) {
    use SongKitId::*;
    match id {
        KingCrimsonDiscipline => (
            "In elkaar grijpende artrock",
            "Twee heldere gitaren verschuiven tegen elkaar, boven een elastische bas en droge drums.",
        ),
        CannonsHurricane => (
            "Nachtelijke synthpop",
            "Ronde analoge bas, glanzende gitaar en een stem als nevel.",
        ),
        InfectedMushroom => (
            "Psytrance en metal",
            "Rollende acidbas, scherpe gitaar en ritmes die haperen en terugvouwen.",
        ),
        ShpongleStarBanner => (
            "Psybient en wereldmuziek",
            "Glijdende bamboefluit, buigende tablaslagen en echo's die om je heen draaien.",
        ),
        ShpongleElation => (
            "Dansende psy-dub",
            "Verende dubbas, antwoordende snaren en fluit, en heldere percussie.",
        ),
        BernsteinAdagio => (
            "Orkestrale klaagzang",
            "Lange gelaagde strijkers, zuiver gestemde akkoorden en plotselinge stilte.",
        ),
        HendrixLittleWing => (
            "Warme buizengitaar",
            "Heldere dubbele noten met zachte buizenvervorming en draaiende galm.",
        ),
        MilesDavisModal => (
            "Ruime modale jazz",
            "Een gedempte trompet die achter de tel speelt en stiltes laat vallen.",
        ),
        SpringsteenFire => (
            "Donkere hartslag",
            "Gedempte gitaar met korte echo, zachte synth en een vast kloppend ritme.",
        ),
        TearsForFears => (
            "Brede jaren-tachtigpop",
            "Wiegende drums, brede synthesizers en glanzende gitaar.",
        ),
        NirvanaKurt => (
            "Grunge van zacht naar hard",
            "Een korrelige stem groeit van een fluistering naar een muur van vervorming.",
        ),
        AviciiHooks => (
            "Folk en dansmuziek",
            "Akoestische aanslag en een stijgend motief op een ritme van drie, drie en twee.",
        ),
        BryanAdamsRun => (
            "Voorwaartse gitaarrock",
            "Strak gedempte snaren en open, lang doorklinkende akkoorden.",
        ),
        KlangkarussellGhostkeeper => (
            "Melodische house",
            "Een diepe pols met vilten piano, houten shakers en een verre stem.",
        ),
        ThieveryLaFemme => (
            "Bossa en dub",
            "Warme gitaren, diepe bas en een zachte Franse stem tegen een geborsteld ritme.",
        ),
        ThieveryLebaneseBlonde => (
            "Sitar en dub",
            "Lang nadreunende sitarsnaren, tabla en warme echo's.",
        ),
    }
}

impl Studio {
    pub(crate) fn essence_controls(&mut self, ui: &mut Ui, kweek: bool, has_tracks: bool) -> bool {
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if kweek {
                egui::ComboBox::from_id_salt("kweek essence")
                    .selected_text(ziel_title(self.songkits.kweek_essence))
                    .show_ui(ui, |ui| {
                        for id in SongKitId::ALL {
                            ui.select_keycap_value(&mut self.songkits.kweek_essence, id, ziel_title(id));
                        }
                    });
            }
            let slider = ui.add(egui::Slider::new(&mut self.songkits.essence_strength, 0.0..=1.0)
                .text("Sterkte").fixed_decimals(2));
            self.note_hover(&slider, "Sterkte", "Bepaalt hoeveel het stuk overneemt van het licht, de diepte, de resonantie en de vorm van de gekozen Ziel.", None);
            let enabled = has_tracks && !self.pending && (kweek || !self.songkits.slots.is_empty())
                && self.songkits.essence_strength > 0.0;
            let response = ui.add_enabled(enabled, Keycap::new("Drapeer Essentie (Heel Stuk)"));
            self.note_hover(&response, "Drapeer Essentie (Heel Stuk)",
                "Pas de resonantie, het loslaten, licht, diepte en vorm van de Ziel toe op je bestaande sporen. Noten en opnamen blijven behouden.",
                Some(if kweek { "Luister in de Proefbak naar Voor en Na en kies Behoud." } else { "Kies één tot drie Zielen. Pas de laag toe in één stap die je kunt terugdraaien." }));
            apply = response.clicked();
        });
        apply
    }

    pub(crate) fn essence_project(&self, source: &Project, kweek: bool) -> Result<Project, String> {
        let slots = if kweek {
            vec![(self.songkits.kweek_essence, 1.0)]
        } else {
            self.songkits
                .slots
                .iter()
                .map(|(id, _)| (*id, 1.0))
                .collect()
        };
        let plan = blend_essences(&slots)?;
        drape_songkit_essence(
            source,
            &plan,
            self.songkits.essence_strength,
            &Default::default(),
        )
    }

    /// Centered modal window for Zielen blending in Studio mode.
    pub(crate) fn open_songkits(&mut self) {
        self.stop_all_auditions();
        if self.main_mode == crate::MainMode::Guide {
            self.guide.detour = Some((
                "Zielen".into(),
                "Kies tot 3 Zielen en meng precies de lagen die je wilt.".into(),
                crate::guide::FocusKind::SongKits,
            ));
        } else {
            self.songkits_open = true;
        }
    }

    pub(crate) fn songkits_workspace(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.horizontal(|ui| {
            ui.label(strong("Zielen", 23.));
            if ui.keycap("← Terug naar Studio").clicked()
                || ui.input(|input| input.key_pressed(Key::Escape))
            {
                self.stop_all_auditions();
                self.songkits_open = false;
            }
        });
        self.draw_songkits_blender(ui, doc, ui.available_height(), true);
    }

    /// Single-focus Zielen card embedded directly inside Guide mode.
    pub(crate) fn guide_songkits_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.draw_songkits_blender(ui, doc, 430.0, false);
            });
    }

    fn blended_zielen(
        &self,
        source: &Project,
        slots: &[(SongKitId, InfluenceLayers)],
    ) -> (Project, nada_core::songkits::SongKitBlendReport) {
        let mut project = source.clone();
        let options = SongKitBlendOptions {
            auto_field_warp: self.songkits.auto_field_warp,
            weirdness: self.songkits.weirdness,
            own_sound_dna: self.songkits.own_sound_dna.clone(),
            osho_threshold: self.songkits.osho_threshold && self.songkits.auto_field_warp,
        };
        let mut slots = slots.to_vec();
        let has_agreement = source
            .plan
            .as_ref()
            .is_some_and(|plan| plan.key.is_some() || plan.tempo_bpm.is_some());
        if has_agreement {
            for (_, layers) in &mut slots {
                layers.key_tempo = false;
            }
        }
        let report = blend_songkits_with_options(&mut project, &slots, &options);
        (project, report)
    }

    fn draw_songkits_blender(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        body_h: f32,
        close_on_blend: bool,
    ) {
        let mut blend_now = false;
        let mut drape_now = false;
        let mut blind_collide = false;
        let mut mutate_now = false;
        let mut trigger_sample: Option<(String, String)> = None;
        let mut remove_slot: Option<usize> = None;
        let mut toggle_kit: Option<SongKitId> = None;
        let mut apply_combo: Option<Vec<(SongKitId, InfluenceLayers)>> = None;
        let mut preview = None;

        // Drop stale own_sound_dna selection if that sound was removed from the project.
        if let Some(chosen) = &self.songkits.own_sound_dna
            && !doc.project.sounds.contains_key(chosen)
        {
            self.songkits.own_sound_dna = None;
        }

        ui.label(small(
            "Kies maximaal drie Zielen. Bepaal zelf welke ritmes, klanken en effecten uit elke kit in je stuk komen.",
        ));
        ui.add_space(6.0);

        self.voice_mic_button(
            ui, crate::voice_mic::VoiceTarget::SongkitsVoiceDna, "Eigen stem-DNA", "Eigen stem-DNA",
            "Neem je stem op. Chimera weeft haar klank door je stuk en neemt haar mee in de combinatie.",
        );

        if let Some(name) = self.audition.guide_card() {
            ui.label(small(format!("Speelt · {name}")).color(GOLD));
        }
        let col_h = (body_h - 75.).max(180.);
        ui.columns(2, |cols| {
            // All available Zielen, with a maximum of three in the blend.
            cols[0].with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(label(format!("{} ZIELEN (KIES TOT 3)", SongKitId::ALL.len())));
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("songkits_catalog_scroll")
                    .max_height(col_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let full_slots = self.songkits.slots.len() >= 3;
                        for id in SongKitId::ALL {
                            let prof = profile(id);
                            let (style, description) = kit_color(id);
                            let selected = self.songkits.slots.iter().any(|(k, _)| *k == id);
                            Frame::new()
                                .fill(if selected {
                                    NEON_DEEP
                                } else {
                                    FIELD
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if selected { NEON_SOFT } else { SOFT_LINE },
                                ))
                                .corner_radius(8.0)
                                .inner_margin(9.0)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        strong(ziel_title(id), 12.6)
                                            .color(BONE),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {:.0} BPM · {}",
                                            style, prof.tempo_bpm, crate::obsidian_page::sculptor::key_name(prof.key)
                                        ))
                                        .size(10.8)
                                        .color(GOLD),
                                    );
                                    ui.add_space(2.0);
                                    let description_label = ui.label(small(description));
                                    self.note_hover(&description_label, prof.title, description, Some("Kies de kit en geef hem een rol met de laagknoppen."));
                                    ui.add_space(5.0);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let playing = self.audition.guide_card() == Some(ziel_title(id));
                                            if ui.small_keycap(if playing { "Stop" } else { "Hoor" }).on_hover_text("Luister naar deze Ziel in je stuk").clicked() {
                                                preview = Some((ziel_title(id).to_owned(), vec![(id, InfluenceLayers::ALL)]));
                                            }
                                            if selected {
                                                let remove = action(ui, "Geselecteerd ×", true);
                                                self.note_hover(&remove, "Ziel verwijderen", "Haal deze kit uit de combinatie. Je arrangement verandert pas als je de combinatie toepast.", None);
                                                if remove.clicked() {
                                                    toggle_kit = Some(id);
                                                }
                                            } else if ui
                                                .add_enabled(
                                                    !full_slots,
                                                    Keycap::new(
                                                        strong("+ Voeg toe", 11.5),
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                toggle_kit = Some(id);
                                            }
                                        });
                                    });
                                });
                        }
                    });
            });

            // --- Right column: Curated combos, Active slots + 6 layer toggles, Blend, Arya/Lyria ---
            cols[1].with_layout(Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt("songkits_mixer_scroll")
                    .max_height(col_h + 22.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 7.0;
                        ui.label(label("KANT-EN-KLARE COMBINATIES"));
                        for combo in curated_blends() {
                            Frame::new()
                                .fill(FIELD)
                                .stroke(Stroke::new(1.0, SOFT_LINE))
                                .corner_radius(7.0)
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(strong(combo.title, 12.0).color(GOLD));
                                    ui.label(RichText::new(combo.subtitle).size(11.0).color(MUTED));
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let playing = self.audition.guide_card() == Some(combo.title);
                                            if ui.small_keycap(if playing { "Stop" } else { "Hoor" }).on_hover_text("Luister naar de combinatie in je stuk").clicked() {
                                                preview = Some((combo.title.to_owned(), combo.slots.to_vec()));
                                            }
                                            if ui.small_keycap("Kies combinatie →").clicked() {
                                                apply_combo = Some(combo.slots.to_vec());
                                            }
                                        });
                                    });
                                });
                        }

                        ui.add_space(4.0);
                        ui.separator();
                        ui.label(label(format!(
                            "JOUW COMBINATIE ({}/3)",
                            self.songkits.slots.len()
                        )));

                        if self.songkits.slots.is_empty() {
                            ui.label(small(
                                "Kies links 1 tot 3 Zielen of kies hierboven een combinatie.",
                            ));
                        } else {
                            for (idx, (kit_id, layers)) in
                                self.songkits.slots.iter_mut().enumerate()
                            {
                                Frame::new()
                                    .fill(FIELD)
                                    .stroke(Stroke::new(1.0, LINE))
                                    .corner_radius(8.0)
                                    .inner_margin(9.0)
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                strong(
                                                    ziel_title(*kit_id),
                                                    12.2,
                                                )
                                                .color(BONE),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui.small_keycap("×").clicked() {
                                                        remove_slot = Some(idx);
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            RichText::new(kit_color(*kit_id).1)
                                                .size(10.6)
                                                .color(MUTED),
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                            for (lbl, flag) in [
                                                ("Toonsoort en tempo", &mut layers.key_tempo),
                                                ("Hoofdklank", &mut layers.lead_neural),
                                                ("Akkoorden", &mut layers.harmony),
                                                ("Ritme", &mut layers.rhythm),
                                                ("Stemkleur", &mut layers.vocal_dna),
                                                ("Motief en effecten", &mut layers.hooks_fx),
                                            ] {
                                                if action(ui, lbl, *flag).clicked() {
                                                    *flag = !*flag;
                                                }
                                            }
                                        });
                                    });
                            }
                        }

                        ui.add_space(4.0);
                        ui.keycap_toggle(
                            &mut self.songkits.auto_field_warp,
                            "Laat de Zielen op elkaar reageren",
                        );
                        if self.songkits.auto_field_warp {
                            self.songkits.osho_threshold = true;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Vervreemding")
                                        .size(11.5)
                                        .color(CYAN),
                                );
                                ui.spacing_mut().slider_width = 140.0;
                                ui.add(
                                    egui::Slider::new(&mut self.songkits.weirdness, 0.0..=1.0)
                                        .custom_formatter(|v, _| {
                                            let pct = (v * 100.0).round() as u32;
                                            if pct <= 15 {
                                                format!("{pct}% (trouw)")
                                            } else if pct >= 75 {
                                                format!("{pct}% (ander heelal)")
                                            } else {
                                                format!("{pct}%")
                                            }
                                        }),
                                );
                            });
                            if !doc.project.sounds.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Eigen klank-DNA (4e hoek):")
                                            .size(11.0)
                                            .color(MUTED),
                                    );
                                    if action(ui, "Uit", self.songkits.own_sound_dna.is_none())
                                        .clicked()
                                    {
                                        self.songkits.own_sound_dna = None;
                                    }
                                    for sound_name in doc.project.sounds.keys().take(4) {
                                        let active = self.songkits.own_sound_dna.as_deref()
                                            == Some(sound_name.as_str());
                                        if action(ui, sound_name, active).clicked() {
                                            self.songkits.own_sound_dna = Some(sound_name.clone());
                                        }
                                    }
                                });
                            }
                        }
                        let can_blend = !self.songkits.slots.is_empty()
                            && self.songkits.slots.iter().any(|(_, l)| l.any());
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    can_blend,
                                    Keycap::new(strong("Meng in Project →", 13.0).color(GOLD))
                                        .min_size(vec2(150.0, 30.0)).accent(GOLD).selected(true),
                                )
                                .clicked()
                            {
                                blend_now = true;
                            }
                            if ui
                                .add(
                                    Keycap::new(
                                        strong("Bots 2 Werelden", 11.8).color(CYAN),
                                    ),
                                )
                                .on_hover_text(
                                    "Blind Alchemy: botst twee onwaarschijnlijke Zielen met live STFT Cross-Warp & neurale textuur",
                                )
                                .clicked()
                            {
                                blind_collide = true;
                            }
                            if !doc.project.tracks.is_empty()
                                && ui
                                    .add(
                                        Keycap::new(
                                            strong("Mutate", 11.8).color(GOLD),
                                        ),
                                    )
                                    .on_hover_text(
                                        "Parallel Universum (1 undo-stap): kruisbestuift Chimera-hoeken, Kala, neural_morph & Field-links zonder noten te wissen",
                                    )
                                    .clicked()
                            {
                                mutate_now = true;
                            }
                            if !self.songkits.slots.is_empty()
                                && ui.keycap("Wis").clicked()
                            {
                                self.songkits.slots.clear();
                            }
                        });

                        drape_now = self.essence_controls(ui, false, !doc.project.tracks.is_empty());

                        if let Some(msg) = &self.songkits.last_message {
                            ui.label(RichText::new(format!("● {msg}")).size(11.2).color(CYAN));
                        }

                        // --- Arya / Lyria Curated Sample Recipes ---
                        if !self.songkits.slots.is_empty() {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.label(label("KLANKRECEPTEN VOOR ARYA EN LYRIA"));
                            for (kit_id, _) in &self.songkits.slots {
                                let prof = profile(*kit_id);
                                for (pi, &prompt) in prof.arya_lyria_prompts.iter().enumerate() {
                                    Frame::new()
                                        .fill(FIELD)
                                        .stroke(Stroke::new(1.0, SOFT_LINE))
                                        .corner_radius(6.0)
                                        .inner_margin(7.0)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    prof.artist, prompt
                                                ))
                                                .size(11.0)
                                                .color(MUTED),
                                            );
                                            ui.add_space(3.0);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_keycap("Maak Sample (Arya/Lyria)")
                                                        .clicked()
                                                    {
                                                        let sample_name = format!(
                                                            "{}-{}",
                                                            prof.id.slug(),
                                                            pi + 1
                                                        );
                                                        trigger_sample =
                                                            Some((sample_name, prompt.to_owned()));
                                                    }
                                                },
                                            );
                                        });
                                }
                            }
                        }
                    });
            });
        });

        if let Some((name, slots)) = preview {
            if self.audition.guide_card() == Some(name.as_str()) {
                self.stop_all_auditions();
            } else {
                let (project, _) = self.blended_zielen(&doc.project, &slots);
                self.seek(self.cue);
                self.start_guide_audition(doc, &name, project);
            }
        }

        // Apply deferred mutations cleanly outside column borrows
        if let Some(combo) = apply_combo {
            self.songkits.slots = combo;
        }
        if let Some(idx) = remove_slot
            && idx < self.songkits.slots.len()
        {
            self.songkits.slots.remove(idx);
        }
        if let Some(id) = toggle_kit {
            if let Some(pos) = self.songkits.slots.iter().position(|(k, _)| *k == id) {
                self.songkits.slots.remove(pos);
            } else if self.songkits.slots.len() < 3 {
                let default_layers = match self.songkits.slots.len() {
                    0 => InfluenceLayers::ALL,
                    1 => InfluenceLayers::LEAD_AND_VOCAL,
                    _ => InfluenceLayers::RHYTHM_AND_FX,
                };
                self.songkits.slots.push((id, default_layers));
            }
        }
        if blind_collide {
            self.songkits.alchemy_salt = self
                .songkits
                .alchemy_salt
                .wrapping_add(0x9E37_79B9_7F4A_7C15);
            self.songkits.slots = blind_alchemy_slots(self.songkits.alchemy_salt);
            self.songkits.auto_field_warp = true;
            self.songkits.osho_threshold = true;
            if self.songkits.weirdness < 0.55 {
                self.songkits.weirdness = 0.65;
            }
            blend_now = true;
        }
        if mutate_now && !doc.project.tracks.is_empty() {
            self.stop_all_auditions();
            self.songkits.alchemy_salt = self
                .songkits
                .alchemy_salt
                .wrapping_add(0xD1B5_4A32_D192_ED03);
            let mut project = doc.project.clone();
            let msg = mutate_project_parallel_universe(&mut project, self.songkits.alchemy_salt);
            self.edit(doc, project);
            self.songkits.last_message = Some(msg.clone());
            self.notice(msg.clone());
            if self.main_mode == crate::MainMode::Guide {
                self.guide.last_applied = Some(msg);
            }
        }
        if drape_now {
            match self.essence_project(&doc.project, false) {
                Ok(project) => {
                    self.stop_all_auditions();
                    self.edit(doc, project);
                    let message = "Essentie over het hele stuk gedrapeerd.";
                    self.songkits.last_message = Some(message.into());
                    self.notice(message);
                }
                Err(error) => self.error(error),
            }
        }
        if blend_now && !self.songkits.slots.is_empty() {
            self.stop_all_auditions();
            let (project, report) = self.blended_zielen(&doc.project, &self.songkits.slots);
            if let Some(first) = report.tracks_added.first() {
                self.select(Channel::Track(first.clone()), None);
            }
            self.edit(doc, project);
            let msg = if report.tracks_added.is_empty() {
                format!(
                    "Tempo & toonsoort overgenomen: {:.0} BPM · {}",
                    report.tempo_bpm, report.key
                )
            } else {
                format!(
                    "Zielen gemengd: {} sporen ({}), {} Field-links · {:.0} BPM · {}",
                    report.tracks_added.len(),
                    report.tracks_added.join(", "),
                    report.links_added,
                    report.tempo_bpm,
                    report.key
                )
            };
            self.songkits.last_message = Some(msg.clone());
            self.notice(msg.clone());
            if self.main_mode == crate::MainMode::Guide {
                self.guide.last_applied = Some(msg);
            }
            if close_on_blend {
                self.songkits_open = false;
            }
        }
        if let Some((sample_name, prompt)) = trigger_sample {
            self.switch_main_mode(crate::MainMode::Studio);
            self.songkits_open = false;
            self.library_for_project_sounds();
            self.sound.composer = true;
            self.sound.mode = crate::panels::Mode::Text;
            self.sound.name = sample_name;
            self.sound.prompt = prompt;
            self.notice("Arya / Lyria sample-prompt klaargezet in Sounds → klik 'Make takes'");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};

    #[test]
    fn king_crimson_can_be_chosen_and_heard_in_the_native_zielen_catalog() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let doc = ui.open_empty_project();
        ui.studio.songkits_open = true;
        ui.draw(vec![]);
        ui.scroll(egui::pos2(240., 420.), -8000.);
        for _ in 0..15 {
            ui.draw(vec![]);
        }
        let frame = ui.draw(vec![]);
        let title = text_rect(&frame, "King Crimson · Discipline");
        assert!(title.top() >= 0. && title.bottom() < 760.);
        let control = |frame: &egui::FullOutput, label: &str| {
            text_rects(frame, label)
                .into_iter()
                .find(|rect| rect.top() > title.bottom() && rect.top() < title.bottom() + 130.)
                .expect("King Crimson card control")
                .center()
        };
        ui.click(control(&frame, "+ Voeg toe"));
        assert!(
            ui.studio
                .songkits
                .slots
                .iter()
                .any(|(id, _)| *id == SongKitId::KingCrimsonDiscipline)
        );
        let frame = ui.draw(vec![]);
        ui.click(control(&frame, "Hoor"));
        assert_eq!(
            ui.studio.audition.guide_card(),
            Some("King Crimson · Discipline")
        );
        assert!(ui.commands.try_iter().any(|command| matches!(command, Command::Preview(base, project) if Arc::ptr_eq(&base, &doc) && project.tracks.len() >= 3)));
    }
}
