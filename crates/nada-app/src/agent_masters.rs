//! One shared, removable set of musical lenses for Agent Nada in every room.
use super::*;
use nada_agent::{MASTERS, MAX_ACTIVE_MASTERS, find_master, normalize_masters};

const SEARCH_ID: &str = "agent_master_search";

impl AgentNada {
    pub(crate) fn close_masters(&mut self) {
        self.masters_open = false;
        self.masters_focus = false;
    }

    pub(crate) fn set_masters(&mut self, masters: &[String]) {
        self.active_masters = normalize_masters(masters);
    }

    pub(crate) fn toggle_master(&mut self, id: &str) {
        let Some(master) = find_master(id) else {
            return;
        };
        let id = master.id;
        if let Some(index) = self.active_masters.iter().position(|active| active == id) {
            self.active_masters.remove(index);
        } else if self.active_masters.len() < MAX_ACTIVE_MASTERS {
            self.active_masters.push(id.to_owned());
        }
    }
}

impl Studio {
    pub(crate) fn master_picker_visible(&self) -> bool {
        self.agent_nada.masters_open
            && !self.stillness
            && ((self.main_mode == MainMode::Guide && self.doc.is_some())
                || self.agent_drawer_visible())
    }

    pub(super) fn master_key(&mut self, ui: &mut Ui) {
        let count = self.agent_nada.active_masters.len();
        let response = ui
            .add(
                Keycap::selectable(
                    self.agent_nada.masters_open || count > 0,
                    small(if count == 0 {
                        "Meesters".into()
                    } else {
                        format!("Meesters ({count})")
                    })
                    .color(BONE),
                )
                .small()
                .led(if count == 0 { MUTED } else { NEON_BRIGHT }),
            )
            .on_hover_text(
                "Luister met de oren van een meester. Combineer maximaal drie muzikale blikken.",
            );
        if response.clicked() {
            self.agent_nada.masters_open = !self.agent_nada.masters_open;
            if self.agent_nada.masters_open {
                self.agent_nada.masters_focus = true;
            }
        }
    }

    pub(super) fn master_chips(&mut self, ui: &mut Ui) {
        if self.agent_nada.active_masters.is_empty() {
            return;
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 4.);
            for id in &self.agent_nada.active_masters {
                if let Some(master) = find_master(id) {
                    let chip = ui
                        .add(
                            Keycap::selectable(
                                true,
                                small(format!(
                                    "{} ×",
                                    if master.id == "js_bach" {
                                        "J.S. Bach"
                                    } else {
                                        master.name
                                    }
                                ))
                                .color(BONE),
                            )
                            .small()
                            .accent(NEON_BRIGHT)
                            .corner_radius(10),
                        )
                        .on_hover_text(format!(
                            "{}\nKlik om deze meester los te laten.",
                            master.tagline_nl
                        ));
                    if chip.clicked() {
                        remove = Some(id.clone());
                    }
                }
            }
        });
        if let Some(id) = remove {
            self.agent_nada.toggle_master(&id);
        }
    }

    pub(crate) fn master_lenses_popup(&mut self, ctx: &Context) {
        if !self.agent_nada.masters_open {
            return;
        }
        let mut open = true;
        let mut toggle = None;
        let mut clear = false;
        egui::Window::new("Meester-Lenzen (max 3 combineren)")
            .id(Id::unique("agent_master_lenses"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(650.)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-22., -106.))
            .frame(cockpit_frame(true).inner_margin(14))
            .show(ctx, |ui| {
                paint_brushed_surface(ui, ui.max_rect(), 8., 0.42, true);
                ui.horizontal(|ui| {
                    let search = ui.add(
                        TextEdit::singleline(&mut self.agent_nada.masters_query)
                            .id(Id::unique(SEARCH_ID))
                            .hint_text("Zoek meester of stijl...")
                            .desired_width((ui.available_width() - 112.).max(100.)),
                    );
                    if self.agent_nada.masters_focus && search.enabled() && !ui.is_sizing_pass() {
                        search.request_focus();
                        self.agent_nada.masters_focus = false;
                    }
                    search.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::TextInput,
                            true,
                            "Zoek meester of stijl",
                        )
                    });
                    clear = ui
                        .add_enabled(
                            !self.agent_nada.active_masters.is_empty(),
                            Keycap::new("Wis alles").small(),
                        )
                        .clicked();
                });
                ui.add_space(6.);
                let query = self.agent_nada.masters_query.trim().to_lowercase();
                let matches: Vec<_> = MASTERS
                    .iter()
                    .filter(|master| {
                        query.is_empty()
                            || format!(
                                "{} {} {} {}",
                                master.id, master.name, master.region, master.tagline_nl
                            )
                            .to_lowercase()
                            .contains(&query)
                    })
                    .collect();
                if matches.is_empty() {
                    ui.label(small(
                        "Geen meester gevonden. Probeer een naam, streek of klank.",
                    ));
                }
                ScrollArea::vertical()
                    .id_salt("agent_masters_catalog")
                    .max_height(342.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let width = ((ui.available_width() - 10.) / 2.).max(100.);
                        egui::Grid::new("agent_masters_grid")
                            .num_columns(2)
                            .min_col_width(width)
                            .max_col_width(width)
                            .spacing(vec2(10., 8.))
                            .show(ui, |ui| {
                                for (index, master) in matches.iter().enumerate() {
                                    let selected = self
                                        .agent_nada
                                        .active_masters
                                        .iter()
                                        .any(|id| id == master.id);
                                    let enabled = selected
                                        || self.agent_nada.active_masters.len()
                                            < MAX_ACTIVE_MASTERS;
                                    // Shared keycap renderer supplies the titanium face, violet rim,
                                    // physical press travel and LED; the text remains real egui text.
                                    let mut text = egui::text::LayoutJob::default();
                                    for line in [
                                        strong(
                                            format!(
                                                "{} {}\n",
                                                if selected { "×" } else { "+" },
                                                master.name
                                            ),
                                            13.,
                                        )
                                        .color(BONE),
                                        RichText::new(format!("{}\n", master.region))
                                            .size(10.5)
                                            .color(MUTED),
                                        small(master.tagline_nl).color(BONE),
                                    ] {
                                        line.append_to(
                                            &mut text,
                                            ui.style(),
                                            egui::FontSelection::Default,
                                            egui::Align::Center,
                                        );
                                    }
                                    text.wrap.max_width = (width - 30.).max(40.);
                                    text.wrap.max_rows = 3;
                                    text.wrap.break_anywhere = true;
                                    let text = ui.fonts_mut(|fonts| fonts.layout_job(text));
                                    let response = ui.add_enabled(
                                        enabled,
                                        Keycap::selectable(selected, text)
                                            .min_size(vec2(width, 70.))
                                            .left()
                                            .led(if selected { NEON_BRIGHT } else { MUTED }),
                                    );
                                    let response = if enabled {
                                        response.on_hover_text(format!(
                                            "{}\n{}",
                                            master.name, master.tagline_nl
                                        ))
                                    } else {
                                        response
                                            .on_disabled_hover_text("Maximaal 3 meesters tegelijk")
                                    };
                                    if response.clicked() {
                                        toggle = Some(master.id);
                                    }
                                    if index % 2 == 1 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                ui.add_space(5.);
                ui.label(small(format!(
                    "{} van {} gekozen",
                    self.agent_nada.active_masters.len(),
                    MAX_ACTIVE_MASTERS
                )));
            });
        if clear {
            self.agent_nada.active_masters.clear();
        }
        if let Some(id) = toggle {
            self.agent_nada.toggle_master(id);
        }
        if !open {
            self.agent_nada.close_masters();
            ctx.memory_mut(|memory| memory.request_focus(Id::unique(INPUT_ID)));
        }
    }
}
