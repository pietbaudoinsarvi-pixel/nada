use super::*;
use nada_core::live::{CausalProbe, DeviceIdentity};
pub(crate) mod glass;
use egui::{Area, Order, Response, RichText, Stroke};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HoverInfo {
    pub title: String,
    pub body: String,
    pub tip: Option<String>,
    anchor_x: Option<f32>,
    target: Option<LensTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LensTarget {
    kind: String,
    channel: Option<Channel>,
    insert: Option<DeviceIdentity>,
    installed: bool,
}

impl HoverInfo {
    pub(crate) fn channel(&self) -> Option<&Channel> {
        self.target.as_ref()?.channel.as_ref()
    }

    fn card_x(&self, workspace: egui::Rect, width: f32) -> f32 {
        if self.anchor_x.is_some_and(|x| x < workspace.center().x) {
            workspace.right() - width
        } else {
            workspace.left()
        }
    }

    fn device(
        channel: Channel,
        insert: Option<DeviceIdentity>,
        kind: &str,
        title: &str,
        anchor_x: Option<f32>,
    ) -> Self {
        Self {
            title: title.into(),
            body: glass::reading(kind)
                .map(|r| r.beats.join(" · "))
                .unwrap_or_default(),
            tip: None,
            anchor_x,
            target: Some(LensTarget {
                channel: Some(channel),
                insert,
                kind: kind.into(),
                installed: true,
            }),
        }
    }
}

impl LensTarget {
    fn slot(&self, project: &Project) -> Option<Option<usize>> {
        let Some(insert) = &self.insert else {
            return Some(None);
        };
        self.channel
            .as_ref()?
            .fx(project)
            .iter()
            .position(|device| insert.matches(device))
            .map(Some)
    }
}

impl HoverInfo {
    pub(crate) fn richting(slot: &mut Option<Self>, resp: &Response, channel: &Channel) {
        if resp.hovered() || resp.has_focus() {
            *slot = Some(Self::device(
                channel.clone(),
                None,
                "space",
                "Richting",
                Some(anchor_x(resp)),
            ));
        }
    }

    pub(crate) fn record(
        slot: &mut Option<Self>,
        response: &Response,
        title: &str,
        body: &str,
        tip: Option<&str>,
    ) {
        if (response.hovered() || slot.is_none())
            && let Some(info) = hover_info(response, title, body, tip)
        {
            *slot = Some(info);
        }
    }
}

fn anchor_x(response: &Response) -> f32 {
    response.hover_pos().unwrap_or(response.rect.center()).x
}

fn hover_info(resp: &Response, title: &str, body: &str, tip: Option<&str>) -> Option<HoverInfo> {
    (resp.hovered() || resp.has_focus()).then(|| HoverInfo {
        title: display_nl::plain_text(title).into_owned(),
        body: display_nl::plain_text(body).into_owned(),
        tip: tip.map(|tip| display_nl::plain_text(tip).into_owned()),
        target: None,
        anchor_x: Some(anchor_x(resp)),
    })
}

impl Studio {
    pub(crate) fn note_hover(
        &mut self,
        resp: &Response,
        title: &str,
        body: &str,
        tip: Option<&str>,
    ) {
        if self.info_view {
            HoverInfo::record(&mut self.hover_info, resp, title, body, tip);
            let family = match title {
                "Reine klank" => "tuning",
                "Kamerband" => "room",
                "Klankbalans" => "balance",
                "Vormgever" => "shape",
                "Verbind sporen" | "Aantrekking" => "field",
                _ => return,
            };
            self.tag_composition(resp, title, family);
        }
    }

    fn tag_composition(&mut self, response: &Response, title: &str, kind: &str) {
        if (response.hovered() || response.has_focus())
            && let Some(info) = self.hover_info.as_mut().filter(|info| info.title == title)
        {
            info.target = Some(LensTarget {
                kind: kind.into(),
                channel: self.track.clone(),
                insert: None,
                installed: false,
            });
        }
    }

    pub(crate) fn note_lens_family(
        &mut self,
        response: &Response,
        title: &str,
        help: &str,
        kind: &str,
    ) {
        HoverInfo::record(&mut self.hover_info, response, title, help, None);
        self.tag_composition(response, title, kind);
    }

    pub(crate) fn open_family_lens(&mut self, kind: &str) {
        let Some(channel) = self.track.clone() else {
            return;
        };
        let Some(reading) = glass::reading(kind) else {
            return;
        };
        let slot = self
            .doc
            .as_ref()
            .and_then(|doc| channel.fx(&doc.project).iter().position(|d| d.kind == kind));
        let insert = slot.and_then(|i| self.lens_device(&channel, Some(i)));
        let mut info = HoverInfo::device(channel, insert, kind, reading.name, None);
        if let Some(target) = &mut info.target {
            target.installed = slot.is_some();
        }
        self.info_view = true;
        self.hover_info = Some(info.clone());
        self.last_hover_info = Some(info);
    }

    fn displayed_device(
        &self,
        channel: &Channel,
        slot: Option<usize>,
    ) -> Option<&nada_core::project::Device> {
        let project = &self.doc.as_ref()?.project;
        match slot {
            Some(i) => channel.fx(project).get(i),
            None => channel.track(project)?.instrument.as_ref(),
        }
    }

    pub(crate) fn lens_device(
        &self,
        channel: &Channel,
        slot: Option<usize>,
    ) -> Option<DeviceIdentity> {
        let d = self.displayed_device(channel, slot)?;
        Some(if slot.is_some() {
            DeviceIdentity::Effect {
                name: d.name.clone()?,
                kind: d.kind.clone(),
            }
        } else {
            DeviceIdentity::Instrument {
                kind: d.kind.clone(),
            }
        })
    }

    pub(crate) fn device_probe(
        &self,
        channel: &Channel,
        slot: Option<usize>,
        kind: &str,
    ) -> Option<&CausalProbe> {
        use nada_core::live::ProbeFamily as F;
        let family = match kind {
            "kielwater" | "kantelglas" | "mondzijde" | "na_je_hand" => F::Sacred,
            "scanned" => F::Scanned,
            "prism" => F::Prism,
            "space" => F::Spatial,
            "memory" => F::Memory,
            "gravity" => F::Gravity,
            "erosion" => F::Erosion,
            "mirror" => F::Mirror,
            "symbiosis" => F::Symbiosis,
            "bridge" => F::Bridge,
            "e8" => F::E8,
            "chimera" => F::Chimera,
            "tanpura" => F::Tanpura,
            "kit" => F::Kit,
            "kala" => F::Kala,
            "eq" => F::Eq,
            "compressor" | "limiter" => F::Compressor,
            "neural_amp" => F::NeuralAmp,
            _ => F::Other,
        };
        let (requested, identity) = self.probe_requested.as_ref()?;
        let v = &self.visuals.latest;
        let tag = self.visuals.expected_probe;
        (tag != 0
            && channel == requested
            && if kind == "space" {
                identity == &DeviceIdentity::Spatial
            } else {
                self.displayed_device(channel, slot)
                    .is_some_and(|d| d.kind == kind && identity.matches(d))
            }
            && v.probe.tag == tag
            && v.probe.family == family as u8)
            .then_some(&v.probe)
    }

    pub(crate) fn rack_probe(
        &self,
        channel: &Channel,
        slot: Option<usize>,
        kind: &str,
    ) -> Option<CausalProbe> {
        if let Some(p) = self.device_probe(channel, slot, kind) {
            return Some(*p);
        }
        // A ringing bridge has its own full source address, even when the probe
        // is following a different effect or physics on another track.
        let v = &self.visuals.latest;
        let device = self.displayed_device(channel, slot)?;
        let name = device.name.as_ref()?;
        if kind != "bridge"
            || device.kind != kind
            || slot.is_none()
            || self
                .probe_requested
                .as_ref()
                .is_none_or(|(ch, _)| ch != channel)
            || v.flags & nada_core::live::AUDIBLE_BRIDGE == 0
            || !self
                .visuals
                .bridges
                .iter()
                .any(|(source, tag)| source == name && *tag == v.bridge_tag)
        {
            return None;
        }
        let mut p = CausalProbe {
            family: nada_core::live::ProbeFamily::Bridge as u8,
            ..Default::default()
        };
        p.state[..2].copy_from_slice(&v.felt_damage_turing[..2]);
        p.state[2..4].copy_from_slice(&v.body_energy);
        Some(p)
    }

    fn listen_lens(&mut self, info: &HoverInfo) {
        let Some(t) = &info.target else { return };
        let Some(doc) = self.doc.clone() else {
            if t.kind == "orbit_rhythm" && self.main_mode == MainMode::Kweek {
                self.compare_kweek_orbit();
            }
            return;
        };
        if t.insert.is_some() {
            if let (Some(channel), Some(Some(slot))) = (&t.channel, t.slot(&doc.project)) {
                self.start_ear_glimpse(channel.clone(), slot, &info.title);
            } else {
                self.notice("Dit effect zit niet meer in het spoor.");
            }
            return;
        }
        let mut beat = if self.running {
            self.position.beat
        } else {
            self.cue
        };
        let mut project = doc.project.clone();
        let mut anchors = None;
        if t.kind == "orbit_rhythm" && self.main_mode == MainMode::Kweek {
            match self.orbit_candidate(&project) {
                Ok((candidate, preview)) => project = preview.audible_project(candidate),
                Err(error) => {
                    self.notice(error);
                    return;
                }
            }
            beat = 0.;
        } else if matches!(t.kind.as_str(), "samaveda" | "motif" | "orbit_rhythm") {
            let Some((candidate, paired)) = self.lens_line_project(&info.title) else {
                self.notice("Kies een notenclip met een frase voor deze vergelijking.");
                return;
            };
            if let Some((track, index, clip, _)) = self.selected_notes(&doc) {
                let first = |c: &NoteClip| {
                    nada_core::project::parse_notes(&c.notes)
                        .ok()?
                        .iter()
                        .map(|n| c.start_beats + n.start_beats)
                        .min_by(f64::total_cmp)
                };
                beat = first(clip).unwrap_or(clip.start_beats);
                if t.kind == "orbit_rhythm"
                    && let Some(Clip::Notes(transformed)) = candidate.tracks[track].clips.get(index)
                    && let Some(at) = first(transformed)
                {
                    beat = beat.min(at);
                }
            }
            project = candidate;
            anchors = paired;
        } else if t.kind == "space" {
            let Some(track) = t.channel.as_ref().and_then(|ch| ch.track_mut(&mut project)) else {
                return;
            };
            track.space = if track.space.is_some() {
                None
            } else {
                Some(nada_core::project::SpacePreset::BehindShoulder.space())
            };
        } else if t.kind == "bass_body" {
            let Some(bass) = t.channel.as_ref().and_then(|ch| ch.track_mut(&mut project)) else {
                return;
            };
            bass.gain_db = (bass.gain_db - 4.).max(-72.);
        } else if t.kind == "balance" {
            self.start_ear_candidate(&info.title, crate::project_io::EarCandidate::Balance, beat);
            return;
        } else if t.kind == "shape" {
            use nada_core::arranger::{VormBoog, arrange_project};
            let shape = VormBoog::ALL
                .into_iter()
                .find(|f| f.label_nl() == info.title)
                .unwrap_or_default();
            match arrange_project(&mut project, shape) {
                Ok(report) => anchors = report.ear_anchors,
                Err(e) => {
                    self.notice(e);
                    return;
                }
            }
        } else if t.kind == "room" {
            let feel = RoomFeel::ALL
                .into_iter()
                .find(|f| f.label_nl() == info.title)
                .unwrap_or_default();
            if let Err(e) = apply_kamerband(&mut project, feel, DEFAULT_AMOUNT) {
                self.notice(e);
                return;
            }
        } else if t.kind == "field" {
            if matches!(info.title.as_str(), "Deel klankkleur" | "Deel ritme") {
                let Some(link) = self
                    .field
                    .selected_link
                    .and_then(|i| project.links.get_mut(i))
                else {
                    return;
                };
                let (amount, contrast) = if info.title == "Deel ritme" {
                    (&mut link.cadence_warp, 0.45)
                } else {
                    (&mut link.sound_warp, 0.62)
                };
                *amount = if *amount > 0. { 0. } else { contrast };
            } else if !apply_weave(&mut project) {
                self.notice("Kies twee sporen om hun wisselwerking te horen.");
                return;
            }
        } else if t.kind == "tuning" {
            project.tuning = (!reine_klank(&project)).then(|| TuningSystem::Shruti22.slug().into());
        } else if !t.installed && nada_core::devices::spec(&t.kind).is_some_and(|s| s.is_effect()) {
            let Some(channel) = &t.channel else { return };
            if channel.track(&project).is_none() && channel.bus(&project).is_none() {
                return;
            }
            let chain = channel.fx_mut(&mut project);
            let name = model::unique(&t.kind, |n| {
                chain.iter().any(|d| d.name.as_deref() == Some(n))
            });
            let mut effect = nada_core::project::Device {
                kind: t.kind.clone(),
                name: Some(name),
                ..Default::default()
            };
            if t.kind == "erosion" {
                effect.params.insert(
                    "material".into(),
                    nada_core::project::Setting::Choice("frost".into()),
                );
            }
            chain.push(effect);
        } else if t.installed {
            let Some(instrument) = t
                .channel
                .as_ref()
                .and_then(|c| c.track_mut(&mut project))
                .and_then(|tr| tr.instrument.as_mut())
                .filter(|d| d.kind == t.kind)
            else {
                return;
            };
            let (key, value) = match t.kind.as_str() {
                "scanned" => ("excite", 0.88),
                "tanpura" => ("jawari", 0.9),
                "chimera" => ("faces", 8.),
                "kit" => ("neural_morph", 0.85),
                "kala" => ("law", 3.),
                _ => return,
            };
            let Some(param) = nada_core::devices::spec(&t.kind)
                .and_then(|s| s.params.iter().find(|p| p.name == key))
            else {
                return;
            };
            let current = instrument
                .params
                .get(key)
                .and_then(|v| v.value(param).ok())
                .unwrap_or(param.default);
            instrument.params.insert(
                key.into(),
                rack::setting(
                    param,
                    if (current - value).abs() < 0.05 {
                        param.min
                    } else {
                        value
                    },
                ),
            );
        } else if let Some(candidate) = self
            .pending_change
            .as_ref()
            .and_then(|p| Project::parse(&p.proposed_text).ok())
        {
            project = candidate;
        } else {
            return;
        }
        let structural = [
            nada_core::samaveda::SamavikaraOp::Virama.label_nl(),
            nada_core::samaveda::SamavikaraOp::Stobha.label_nl(),
            nada_core::arranger::VormBoog::SamavedaKoor.label_nl(),
        ]
        .contains(&info.title.as_str());
        if structural && anchors.is_none() {
            self.notice("Deze beweging heeft nog geen gedeelde aanloop om te vergelijken.");
            return;
        }
        if let Some(pair) = anchors {
            self.start_ear_candidate(
                &info.title,
                crate::project_io::EarCandidate::Anchored(
                    Box::new(project),
                    pair,
                    Default::default(),
                ),
                beat,
            );
        } else {
            self.start_ear_preview(&info.title, project, beat);
        }
    }

    pub(crate) fn rack_lens_hover(
        &mut self,
        r: &Response,
        channel: &Channel,
        slot: Option<usize>,
        kind: &str,
        title: &str,
        installed: bool,
    ) {
        if !(r.hovered() || r.has_focus() || r.dragged()) {
            return;
        }
        self.rack_probe_target = Some((channel.clone(), slot));
        if let Some(reading) = glass::reading(kind) {
            let mut info = HoverInfo::device(
                channel.clone(),
                slot.and_then(|i| self.lens_device(channel, Some(i))),
                kind,
                title,
                Some(anchor_x(r)),
            );
            info.body = reading.beats.join(" · ");
            if let Some(t) = &mut info.target {
                t.installed = installed;
            }
            self.hover_info = Some(info);
        }
    }

    pub(crate) fn rack_face_hover(
        &mut self,
        response: &Response,
        channel: &Channel,
        slot: Option<usize>,
        kind: &str,
    ) {
        if !response.container_contains_pointer() {
            return;
        }
        let Some(reading) = glass::reading(kind) else {
            return;
        };
        self.rack_probe_target = Some((channel.clone(), slot));
        let insert = slot.and_then(|i| self.lens_device(channel, Some(i)));
        if self
            .hover_info
            .as_ref()
            .and_then(|h| h.target.as_ref())
            .is_some_and(|t| {
                t.channel.as_ref() == Some(channel) && t.insert == insert && t.kind == kind
            })
        {
            return;
        }
        self.hover_info = Some(HoverInfo::device(
            channel.clone(),
            insert,
            kind,
            reading.name,
            Some(anchor_x(response)),
        ));
    }

    fn sync_lens_probe(&mut self) {
        let hover_target = self
            .info_view
            .then_some(self.last_hover_info.as_ref())
            .flatten()
            .and_then(|h| h.target.as_ref());
        let lens = hover_target
            .filter(|t| t.installed && t.channel.as_ref() == self.track.as_ref())
            .and_then(|t| Some((t.channel.clone()?, t.slot(&self.doc.as_ref()?.project)?)));
        let selected = if self.main_mode == MainMode::Studio
            && self.editor == Editor::Devices
            && !self.stillness
        {
            self.rack_probe_target
                .clone()
                .filter(|(ch, _)| Some(ch) == self.track.as_ref())
                .or_else(|| {
                    let ch = self.track.as_ref()?;
                    let doc = self.doc.as_ref()?;
                    if ch
                        .track(&doc.project)
                        .is_some_and(|t| t.instrument.is_some())
                    {
                        Some((ch.clone(), None))
                    } else {
                        ch.fx(&doc.project).first().map(|_| (ch.clone(), Some(0)))
                    }
                })
        } else {
            None
        };
        let spatial = hover_target
            .filter(|t| t.kind == "space")
            .and_then(|t| Some((t.channel.clone()?, DeviceIdentity::Spatial)));
        let target = spatial.or_else(|| {
            lens.or(selected)
                .and_then(|(ch, slot)| Some((ch.clone(), self.lens_device(&ch, slot)?)))
        });
        if target != self.probe_requested {
            let request = self.visuals.new_probe_request();
            self.audio(AudioCommand::WatchProbe(request, target.clone()));
            self.probe_requested = target;
        }
    }

    pub(crate) fn lens_f1(&mut self, ctx: &Context) -> bool {
        if self.stillness
            || self.shortcuts_open
            || self.dialog.is_some()
            || self.export.is_some()
            || self.settings
        {
            return false;
        }
        if !self.info_view {
            let Some(info) = self.hover_info.clone().filter(|h| h.target.is_some()) else {
                return false;
            };
            self.toggle_info_view();
            self.last_hover_info = Some(info);
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("lens_details"), true));
        } else {
            if !self
                .last_hover_info
                .as_ref()
                .is_some_and(|h| h.target.is_some())
            {
                return false;
            }
            let id = egui::Id::unique("lens_details");
            ctx.data_mut(|d| {
                let old = d.get_temp::<bool>(id).unwrap_or_default();
                d.insert_temp(id, !old)
            });
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("focus_lens_ear"), true));
        true
    }

    pub(crate) fn lens_has_focus(&self, ctx: &Context) -> bool {
        self.info_view
            && self
                .last_hover_info
                .as_ref()
                .is_some_and(|h| h.target.is_some())
            && ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::unique("nada_info_view").with("focus"))
                    .unwrap_or_default()
            })
    }

    pub(super) fn toggle_info_view(&mut self) {
        self.info_view = !self.info_view;
        self.prefs.info_view = self.info_view;
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    pub(crate) fn show_info_view(
        &mut self,
        ctx: &Context,
        mut workspace: egui::Rect,
        bottom_bar_top: f32,
    ) {
        if self.stillness {
            self.last_hover_info = self.last_hover_info.take().filter(|h| h.target.is_none());
            self.hover_info = self.hover_info.take().filter(|h| h.target.is_none());
            self.rack_probe_target = None;
        }
        if !self.info_view
            || (self.spatial_open && self.main_mode == MainMode::Studio)
            || self.dialog.is_some()
            || self.export.is_some()
            || self.settings
        {
            self.last_hover_info = None;
            self.sync_lens_probe();
            return;
        }
        let area_id = egui::Id::unique("nada_info_view");
        let over_lens = egui::AreaState::load(ctx, area_id).is_some_and(|area| {
            ctx.pointer_hover_pos()
                .is_some_and(|p| area.rect().contains(p))
        });
        let focused = ctx.data(|d| {
            d.get_temp::<bool>(area_id.with("focus"))
                .unwrap_or_default()
        });
        if (!over_lens && !focused || self.last_hover_info.is_none())
            && let Some(info) = &self.hover_info
        {
            self.last_hover_info = Some(info.clone());
        }
        if self.tutorial_goal() == Some(crate::StepGoal::LensHear)
            && let Some(ch) = self.track.as_ref().filter(|ch| ch.name() == "warme_bas")
            && self.last_hover_info.as_ref().and_then(HoverInfo::channel) != Some(ch)
        {
            self.last_hover_info = Some(HoverInfo::device(
                ch.clone(),
                None,
                "bass_body",
                "Lichaam van de bas",
                None,
            ));
        }
        self.sync_lens_probe();
        let Some(info) = self.last_hover_info.clone() else {
            return;
        };
        workspace.max.y = workspace.max.y.min(bottom_bar_top);
        let workspace = workspace.shrink2(vec2(12., 7.));
        if workspace.width() < 160. || workspace.height() < 78. {
            return;
        }
        if let Some(t) = &info.target
            && let Some(reading) = glass::for_control(
                &t.kind,
                &info.title,
                &info.body,
                self.doc
                    .as_ref()
                    .and_then(|d| d.project.tuning.as_deref())
                    .and_then(TuningSystem::from_slug)
                    == Some(TuningSystem::Shruti22),
            )
        {
            self.show_family_lens(ctx, workspace, &info, t, reading);
            return;
        }
        let start = self.on_start();
        let width = workspace.width().min(if start { 368. } else { 320. });
        let height = workspace.height().min(if start { 90. } else { 112. });
        let x = info.card_x(workspace, width);
        let area = Area::new(egui::Id::unique("nada_info_view"))
            .constrain_to(workspace)
            .fixed_pos(egui::pos2(x, workspace.bottom() - height))
            .default_height(height)
            .default_width(width)
            .order(Order::Foreground)
            .movable(false);
        let ask = area
            .show(ctx, |ui| {
                cockpit_frame(false)
                    .fill(DARK)
                    .stroke(Stroke::new(1., LINE))
                    .inner_margin(if start { 8 } else { 12 })
                    .show(ui, |ui| {
                        ui.set_width(width - if start { 18. } else { 26. });
                        let ask = |ui: &mut Ui| {
                            ui.add_enabled(
                                !self.agent_nada.busy(),
                                Keycap::new("Vraag hierover").small(),
                            )
                            .clicked()
                        };
                        let details = |ui: &mut Ui| {
                            ui.label(RichText::new(&info.body).color(MUTED));
                            if let Some(tip) = &info.tip {
                                ui.label(small(tip));
                            }
                        };
                        let margin = if start { 16. } else { 24. };
                        ui.set_height(height - margin - 2.);
                        ui.spacing_mut().item_spacing.y = 3.;
                        ui.spacing_mut().interact_size.y = 18.;
                        let header = ui.horizontal_top(|ui| {
                            let max_title = if start {
                                ui.available_width()
                            } else {
                                (ui.available_width() - 99.).max(46.)
                            };
                            ui.add_sized(
                                [max_title, 0.],
                                egui::Label::new(strong(&info.title, 14.)).truncate(),
                            )
                            .on_hover_text(&info.title);
                            !start && ask(ui)
                        });
                        let room = height - header.response.rect.height() - margin - 6.;
                        egui::ScrollArea::vertical()
                            .id_salt(&info.title)
                            .auto_shrink([false, true])
                            .max_height(room.max(14.))
                            .show(ui, details);
                        header.inner
                    })
                    .inner
            })
            .inner;
        if ask {
            let question = format!(
                "Wat doet '{}' precies en wat hoor ik als ik het gebruik?",
                info.title
            );
            self.agent_nada.pinned_info = Some(info);
            self.open_agent_nada();
            self.ask_agent_nada(ctx, question);
        }
    }
    fn show_family_lens(
        &mut self,
        ctx: &Context,
        workspace: egui::Rect,
        info: &HoverInfo,
        target: &LensTarget,
        reading: glass::Reading<'_>,
    ) {
        use egui::{Align2, FontId, Rect, StrokeKind, pos2};
        let width = 392_f32.min(workspace.width());
        let height = 136_f32.min(workspace.height());
        let x = info.card_x(workspace, width);
        let id = egui::Id::unique("nada_info_view");
        let details = egui::Id::unique("lens_details");
        let ear_hold = id.with("hold");
        let probe = target
            .channel
            .as_ref()
            .and_then(|ch| {
                let slot = target.slot(&self.doc.as_ref()?.project)?;
                self.device_probe(ch, slot, &target.kind)
            })
            .copied()
            .filter(|_| target.installed);
        let mut plot = glass::Plot::default();
        if target.kind == "eq"
            && let Some(ch) = &target.channel
            && let Some(slot) = self.doc.as_ref().and_then(|d| target.slot(&d.project))
            && let Some(device) = self.displayed_device(ch, slot).filter(|d| d.kind == "eq")
        {
            plot = self.eq_lens_plot(ch, slot, device);
        } else if target.kind == "balance" {
            plot.bands = self
                .guide
                .proef
                .as_ref()
                .zip(self.pending_change.as_ref())
                .filter(|(p, c)| p.text == c.proposed_text)
                .and_then(|(p, _)| p.summary.as_ref()?.band_deltas);
            plot.bands = self.ear_bands(&info.title).or(plot.bands);
        } else if target.kind == "samaveda" {
            plot.ladder = self.lens_ladder(&info.title, ctx.global_style().animation_time > 0.);
        }
        let mut preview_phase = self.ear_preview_phase(&info.title);
        if target.kind == "orbit_rhythm" && self.main_mode == MainMode::Kweek {
            let comparison = self.kweek_orbit_comparison_phase();
            if comparison > 0. {
                preview_phase = comparison;
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        }
        let phase = probe.map_or(0., |p| p.ear_phase).max(preview_phase);
        let (press, held, released, ask) = Area::new(id)
            .fixed_pos(pos2(x, workspace.bottom() - height))
            .default_size(vec2(width, height))
            .movable(false)
            .order(Order::Foreground)
            .constrain_to(workspace)
            .show(ctx, |ui| {
                let (face, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
                let p = ui.painter().clone();
                p.rect(face, 7., PANEL, Stroke::new(1., LINE), StrokeKind::Inside);
                paint_brushed_surface(ui, face, 7., 0.8, false);
                p.rect_stroke(
                    face.shrink(2.),
                    5.,
                    Stroke::new(1., RAISED),
                    StrokeKind::Inside,
                );
                let f = face.shrink2(vec2(10., 6.));
                let title = if info.title == reading.name {
                    reading.name.to_owned()
                } else {
                    format!("{} · {}", reading.name, info.title)
                };
                let head = Rect::from_min_size(f.min, vec2(f.width() - 69., 22.));
                p.with_clip_rect(head).text(
                    head.left_center(),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(14.),
                    BONE,
                );
                let detail_on = ctx.data(|d| d.get_temp::<bool>(details).unwrap_or_default());
                let pro = detail_on || ui.input(|i| i.modifiers.shift);
                let detail_rect =
                    Rect::from_min_size(pos2(f.right() - 62., f.top()), vec2(62., 21.));
                let detail = ui
                    .put(
                        detail_rect,
                        Keycap::selectable(pro, "Detail").small().truncate(),
                    )
                    .on_hover_text("Technische werking · Shift of F1");
                if detail.clicked() {
                    ctx.data_mut(|d| d.insert_temp(details, !detail_on));
                }
                let width = (f.width() * 0.3925).min(146.);
                let glass_rect =
                    Rect::from_min_size(pos2(f.left(), f.top() + 26.), vec2(width, 60.));
                let inset = if matches!(target.kind.as_str(), "orbit_rhythm" | "scanned" | "prism")
                {
                    Rect::from_center_size(
                        glass_rect.center(),
                        vec2(134_f32.min(glass_rect.width()), 37.),
                    )
                } else {
                    glass_rect
                };
                if target.kind == "orbit_rhythm" {
                    let chart = if self.main_mode == MainMode::Kweek {
                        self.kweek_orbit_glass()
                    } else {
                        self.orbit_glass()
                    };
                    if let Some(data) = chart {
                        glass::orbit(&p, inset, Some(data));
                    } else {
                        let doc = self.doc.as_ref();
                        let bar = doc.map_or(4., |d| d.project.beats_per_bar());
                        let tempo = doc.map_or(120., |d| d.project.tempo_bpm);
                        let report =
                            nada_core::orbit_rhythm::bar_report(bar, tempo, Default::default())
                                .ok();
                        glass::orbit(&p, inset, report.as_ref().map(|r| (r, bar, None)));
                    }
                } else {
                    glass::paint_plot(&p, inset, &target.kind, probe.as_ref(), true, &plot);
                }
                if preview_phase > 0. {
                    let pane = glass_rect.shrink(6.);
                    p.vline(
                        pane.left() + pane.width() * preview_phase,
                        pane.top()..=pane.bottom() - 11.,
                        Stroke::new(1.2, GOLD),
                    );
                }
                let seal = Rect::from_min_max(
                    pos2(glass_rect.right() + 9., glass_rect.top()),
                    pos2(f.right(), glass_rect.bottom()),
                );
                if pro {
                    let galley = p.layout(
                        if target.kind == "samaveda" {
                            let school = plot.ladder.school;
                            let (_, hz, depth) = school.profile();
                            let rungs = school
                                .yamas()
                                .iter()
                                .map(|c| format!("{c:.2}"))
                                .collect::<Vec<_>>()
                                .join(" · ");
                            format!("{rungs} cent. Trilling {depth:.0} cent op {hz:.1} Hz.")
                        } else {
                            info.tip.as_deref().unwrap_or(reading.detail).to_string()
                        },
                        FontId::proportional(11.),
                        BONE,
                        seal.width() - 4.,
                    );
                    p.with_clip_rect(seal)
                        .galley(seal.left_top() + vec2(2., 2.), galley, BONE);
                } else if let Some(text) = reading.significance {
                    let inset = seal.shrink2(vec2(2., 1.));
                    let galley =
                        p.layout(text.into(), FontId::proportional(12.), BONE, inset.width());
                    p.with_clip_rect(inset).galley(
                        inset.left_center() - vec2(0., galley.size().y * 0.5),
                        galley,
                        BONE,
                    );
                } else {
                    for (i, text) in reading.beats.into_iter().enumerate() {
                        let y = seal.top() + 9. + 20. * i as f32;
                        p.circle_filled(
                            pos2(seal.left() + 2., y),
                            1.6,
                            if i == 2 { GOLD } else { MUTED },
                        );
                        p.with_clip_rect(seal).text(
                            pos2(seal.left() + 10., y),
                            Align2::LEFT_CENTER,
                            text,
                            FontId::proportional(12.),
                            if i == 0 { BONE } else { MUTED },
                        );
                    }
                }
                let foot = Rect::from_min_size(pos2(f.left(), f.bottom() - 30.), vec2(width, 30.));
                let ear = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
                        ui.spacing_mut().interact_size = foot.size();
                        crate::glyphs::ear_key(ui, foot.size(), phase)
                    })
                    .inner;
                crate::spotlight(ui, crate::SpotlightTarget::LensEar, ear.rect);
                if ctx
                    .data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("focus_lens_ear")))
                    .unwrap_or(false)
                {
                    ear.request_focus();
                }
                let space =
                    ear.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space));
                let down = ear.is_pointer_button_down_on();
                let pressed = down && ui.input(|i| i.pointer.primary_pressed());
                let hold = ctx.data(|d| d.get_temp::<bool>(ear_hold).unwrap_or_default());
                let extend = down
                    && !hold
                    && ui.input(|i| {
                        i.pointer
                            .press_start_time()
                            .is_some_and(|start| i.time - start > 0.38)
                    });
                if down && !hold {
                    ctx.request_repaint_after(Duration::from_millis(32));
                }
                if extend || hold && !down {
                    ctx.data_mut(|d| d.insert_temp(ear_hold, extend));
                }
                let ask_rect = Rect::from_min_max(
                    pos2(seal.left(), foot.top()),
                    pos2(seal.right(), foot.bottom()),
                );
                let ask = ui.put(ask_rect, Keycap::new("Vraag hierover").small());
                let focused = detail.has_focus() || ear.has_focus() || ask.has_focus();
                let pinned = focused && !ui.input(|i| i.pointer.is_moving());
                ctx.data_mut(|d| d.insert_temp(id.with("focus"), pinned));
                (
                    pressed
                        || space
                        || ear.clicked() && !ui.input(|i| i.pointer.primary_released()),
                    extend,
                    hold && !down,
                    ask.clicked() && !self.agent_nada.busy(),
                )
            })
            .inner;
        if press {
            self.listen_lens(info);
        }
        if held {
            self.hold_ear_glimpse(true);
        }
        if released {
            self.hold_ear_glimpse(false);
        }
        if ask {
            let track = target.channel.as_ref().map_or("het stuk", Channel::name);
            let question = format!(
                "Wat hoor ik bij {} op {} als ik {} gebruik? {}",
                reading.name, track, info.title, reading.beats[2]
            );
            self.agent_nada.pinned_info = Some(info.clone());
            self.open_agent_nada();
            self.ask_agent_nada(ctx, question);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};
    use egui::{Event, RawInput, Rect};

    #[test]
    fn lens_ear_key_starts_the_selected_insert_without_writing_the_project() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let name = model::add_track(&mut project, "Snaren", None);
        project
            .tracks
            .get_mut(&name)
            .unwrap()
            .fx
            .push(nada_core::project::Device {
                kind: "memory".into(),
                name: Some("nabeeld".into()),
                ..Default::default()
            });
        let doc = Arc::new(base.with_project(project.clone()));
        ui.studio.doc = Some(doc.clone());
        ui.studio.main_mode = MainMode::Studio;
        ui.studio.agent_nada.open = false;
        ui.studio.track = Some(Channel::Track(name.clone()));
        ui.studio.info_view = false;
        ui.draw(vec![]);
        let frame = ui.draw(vec![]);
        let title = text_rect(&frame, "Nabeeld").center();
        ui.draw(vec![Event::PointerMoved(title)]);
        let f1 = Event::Key {
            key: Key::F1,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ui.draw(vec![f1]);
        assert!(ui.studio.info_view);
        assert!(!ui.studio.shortcuts_open);
        let frame = ui.draw(vec![]);
        let ear = text_rect(&frame, "Hoor het verschil").center();
        let area = egui::AreaState::load(&ui.ctx, egui::Id::unique("nada_info_view"))
            .unwrap()
            .rect();
        assert_eq!(area.size(), vec2(392., 136.));
        assert!(ui.ctx.egui_wants_keyboard_input());
        assert!(!ui.ctx.text_edit_focused());
        ui.draw(vec![Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(ui.studio.running);
        assert!(matches!(
            ui.studio.audition.owner(),
            Some(AuditionOwner::EarGlimpse(_))
        ));
        assert_eq!(
            ui.audio
                .try_iter()
                .filter(|c| matches!(c, AudioCommand::Glimpse { .. }))
                .count(),
            1
        );

        ui.draw(vec![Event::Text("?".into())]);
        assert!(ui.studio.shortcuts_open);
        ui.draw(vec![Event::Text("?".into())]);
        assert!(!ui.studio.shortcuts_open);
        ui.click(ear);
        assert!(ui.audio.try_iter().any(|c|matches!(c,AudioCommand::Glimpse{channel:Channel::Track(n),fx_index:0,..} if n==name)));
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, project);
        assert!(ui.studio.pending_change.is_none());
    }

    #[test]
    fn pinned_lens_resolves_the_same_named_insert_after_reordering_and_undo() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let track = model::add_track(&mut project, "Snaren", None);
        project.tracks.get_mut(&track).unwrap().fx = ["nabeeld", "naar_achter"]
            .map(|name| nada_core::project::Device {
                kind: "memory".into(),
                name: Some(name.into()),
                ..Default::default()
            })
            .into();
        let doc = Arc::new(base.with_project(project.clone()));
        ui.studio.doc = Some(doc.clone());
        ui.studio.main_mode = MainMode::Studio;
        ui.studio.agent_nada.open = false;
        ui.studio.track = Some(Channel::Track(track.clone()));
        ui.studio.open_family_lens("memory");
        ui.draw(vec![]);
        let frame = ui.draw(vec![]);
        let ear = text_rect(&frame, "Hoor het verschil").center();
        ui.draw(vec![Event::PointerMoved(ear)]);

        project.tracks.get_mut(&track).unwrap().fx.swap(0, 1);
        ui.studio.doc = Some(Arc::new(doc.with_project(project.clone())));
        for expected_slot in [1, 0] {
            ui.click(ear);
            assert!(ui.audio.try_iter().any(|command| {
                matches!(command, AudioCommand::Glimpse {
                    channel: Channel::Track(name),
                    fx_index,
                    device: DeviceIdentity::Effect { name: insert, .. },
                    ..
                } if name == track && fx_index == expected_slot && insert == "nabeeld")
            }));
            ui.studio.doc = Some(doc.clone());
        }

        project.tracks.get_mut(&track).unwrap().fx.pop();
        ui.studio.doc = Some(Arc::new(doc.with_project(project)));
        ui.click(ear);
        assert!(
            !ui.audio
                .try_iter()
                .any(|c| matches!(c, AudioCommand::Glimpse { .. }))
        );
        assert_eq!(ui.studio.status, "Dit effect zit niet meer in het spoor.");
    }

    #[test]
    fn rack_reads_the_named_gravity_and_ringing_bridge_from_the_acknowledged_deck() {
        use nada_core::live::{
            AUDIBLE_BRIDGE, ProbeFamily, ProbeOwner, VisualTelemetry, probe_tag,
        };
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let track = model::add_track(&mut project, "Samenspel", None);
        let channel = Channel::Track(track.clone());
        project.tracks.get_mut(&track).unwrap().fx = ["gravity", "bridge"]
            .map(|kind| nada_core::project::Device {
                kind: kind.into(),
                name: Some(kind.into()),
                ..Default::default()
            })
            .into();
        ui.studio.doc = Some(Arc::new(base.with_project(project)));
        ui.studio.probe_requested = Some((
            channel.clone(),
            ui.studio.lens_device(&channel, Some(0)).unwrap(),
        ));
        let gravity = probe_tag(7, ProbeOwner::Track(1), Some(2));
        let bridge = probe_tag(7, ProbeOwner::Track(1), Some(3));
        let request = ui.studio.visuals.new_probe_request();
        ui.studio
            .visuals
            .probe_armed(request, gravity, vec![("bridge".into(), bridge)]);
        let mut snapshot = VisualTelemetry {
            flags: AUDIBLE_BRIDGE,
            bridge_tag: bridge,
            felt_damage_turing: [0.6, 0.2, 0.],
            body_energy: [0.3, 0.1],
            probe: CausalProbe {
                tag: gravity,
                family: ProbeFamily::Gravity as u8,
                state: [0.78; 16],
                ..Default::default()
            },
            ..Default::default()
        };
        ui.studio.visuals.ingest(snapshot);
        assert_eq!(
            ui.studio
                .rack_probe(&channel, Some(0), "gravity")
                .unwrap()
                .state[1],
            0.78
        );
        assert_eq!(
            ui.studio
                .rack_probe(&channel, Some(1), "bridge")
                .unwrap()
                .state[..4],
            [0.6, 0.2, 0.3, 0.1]
        );
        snapshot.probe.tag = probe_tag(6, ProbeOwner::Track(1), Some(2));
        snapshot.bridge_tag = probe_tag(7, ProbeOwner::Track(0), Some(3));
        ui.studio.visuals.ingest(snapshot);
        assert!(ui.studio.rack_probe(&channel, Some(0), "gravity").is_none());
        assert!(ui.studio.rack_probe(&channel, Some(1), "bridge").is_none());
    }

    #[test]
    fn glass_moves_with_gravity_and_bridge_samples_and_is_still_on_repaint() {
        fn render(kind: &str, s: &[f32; 16]) -> Vec<egui::epaint::ClippedShape> {
            let ctx = Context::default();
            let probe = CausalProbe {
                state: *s,
                ..Default::default()
            };
            let mut out = ctx.run_ui(Default::default(), |ui| {
                glass::paint(
                    ui.painter(),
                    Rect::from_min_size(egui::pos2(14., 10.), vec2(146., 60.)),
                    kind,
                    Some(&probe),
                    true,
                )
            });
            out.textures_delta.clear();
            out.shapes
        }
        let mut a = [0.35; 16];
        let gravity = render("gravity", &a);
        let bridge = render("bridge", &a);
        assert_eq!(gravity, render("gravity", &a));
        assert_eq!(bridge, render("bridge", &a));
        a[0] = 0.79;
        assert_ne!(gravity, render("gravity", &a));
        assert_ne!(bridge, render("bridge", &a));
        assert_ne!(gravity, bridge);
    }

    #[test]
    fn info_card_stays_opposite_the_hover_and_can_be_clicked() {
        let ctx = Context::default();
        let mut harness = TestUi::new();
        harness.open_empty_project();
        let mut studio = harness.studio;
        studio.info_view = true;
        studio.main_mode = MainMode::Studio;
        let view = Rect::from_min_size(egui::Pos2::ZERO, vec2(1080., 620.));
        let workspace = Rect::from_min_size(view.min, vec2(780., 620.));
        let id = egui::Id::unique("nada_info_view");
        let requests = crate::agent_nada::mock_worker(&mut studio);
        let session = studio.agent_nada.conversation.session_id();
        studio
            .agent_nada
            .conversation
            .record_local_reply("Wat hoor ik?", "Luister naar de inzet.");
        studio.agent_nada.open = false;
        let mut render = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(view),
                    events,
                    ..Default::default()
                },
                |ui| {
                    studio.hover_info = None;
                    for (x, title) in [(30.0, "Left control"), (500.0, "Right control")] {
                        let rect = Rect::from_center_size(egui::pos2(x, 480.0), vec2(40., 30.));
                        let response =
                            ui.interact(rect, egui::Id::unique(title), egui::Sense::click());
                        studio.note_hover(&response, title, "Control help", None);
                    }
                    studio.show_info_view(&ctx, workspace, view.bottom());
                },
            );
            output.textures_delta.clear();
            output
        };
        render(vec![]);
        for (x, right) in [(30.0, true), (500.0, false)] {
            render(vec![Event::PointerMoved(egui::pos2(x, 480.))]);
            render(vec![]);
            let rect = egui::AreaState::load(&ctx, id).unwrap().rect();
            assert_eq!(rect.center().x > workspace.center().x, right);
        }
        let frame = render(vec![]);
        let link = text_rect(&frame, "Vraag hierover").center();
        let button = |pressed| Event::PointerButton {
            pos: link,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(link)]);
        render(vec![button(true)]);
        render(vec![button(false)]);
        assert!(studio.agent_nada.open);
        assert!(studio.agent_nada.busy());
        assert_eq!(
            studio.agent_nada.messages[0].prompt,
            "Wat doet 'Right control' precies en wat hoor ik als ik het gebruik?"
        );
        assert_eq!(
            studio.agent_nada.pinned_info.as_ref().unwrap().title,
            "Right control"
        );
        let (request, _) = requests.try_recv().unwrap();
        assert_eq!(request.conversation.session_id(), session);
        assert_eq!(request.conversation.visible_turns().len(), 1);
        assert_eq!(
            request.direction.studio.hovered_title.as_deref(),
            Some("Right control")
        );
    }

    #[test]
    fn info_view_clears_bottom_controls_in_each_mode_at_1080_by_620() {
        let mut ui = TestUi::new();
        ui.studio.info_view = true;
        ui.studio.last_hover_info = Some(HoverInfo {
            title: "Info View".into(),
            body: "Read about the active control.".into(),
            tip: None,
            anchor_x: Some(0.),
            target: None,
        });
        let card = |ctx: &Context| {
            egui::AreaState::load(ctx, egui::Id::unique("nada_info_view"))
                .unwrap()
                .rect()
        };
        let doc = ui.open_empty_project();
        let proposed = "tempo_bpm = 132";
        let change = PendingChange {
            dir: doc.dir.clone(),
            original_text: doc.text.clone(),
            proposed_text: proposed.into(),
            generated_files: vec![],
            diff: nada_agent::ProjectDiff::between(&doc.text, proposed),
            wrote_full_project: false,
        };
        for drawer in [false, true] {
            ui.studio.agent_nada.open = drawer;
            ui.studio.pending_change = Some(Box::new(change.clone()));
            for mode in [MainMode::Studio, MainMode::Guide] {
                ui.studio.main_mode = mode;
                ui.draw(vec![]);
                let frame = ui.draw(vec![]);
                let card = card(&ui.ctx);
                let discard = if mode == MainMode::Guide {
                    "Laat vallen"
                } else {
                    "Weggooien"
                };
                for control in ["Mijn stuk", "Voorstel", "Zet in mijn stuk", discard] {
                    assert!(
                        !card.intersects(text_rect(&frame, control)),
                        "{mode:?}, {control}"
                    );
                }
                if drawer && mode == MainMode::Studio {
                    assert!(card.right() < text_rect(&frame, "(·) Agent Nada").left());
                }
            }
        }
        ui.studio.main_mode = MainMode::Kweek;
        for stillness in [false, true] {
            ui.studio.stillness = stillness;
            ui.draw(vec![]);
            let frame = ui.draw(vec![]);
            assert!(card(&ui.ctx).bottom() < text_rect(&frame, "Tik").top());
        }
    }

    #[test]
    fn info_card_keeps_start_modes_and_projects_reachable() {
        for size in [vec2(1080., 620.), vec2(1280., 760.)] {
            for anchor_x in [None, Some(0.)] {
                let mut ui = TestUi::new();
                ui.size = size;
                ui.studio.info_view = true;
                ui.studio.last_hover_info = Some(HoverInfo {
                    title: "Inktstreek".into(),
                    body: "Houd de streek vast om te luisteren. Laat los om een klank uit te laten waaieren. ".repeat(4),
                    tip: Some("Spatie".into()),
                    anchor_x,
                    target: None,                });
                ui.draw(vec![]);
                let frame = ui.draw(vec![]);
                let card = egui::AreaState::load(&ui.ctx, egui::Id::unique("nada_info_view"))
                    .unwrap()
                    .rect();
                for name in [
                    "Guide",
                    "Kweek",
                    "Studio",
                    "Open een project...",
                    "Recent",
                    "Voorbeelden",
                ] {
                    assert!(
                        !card.intersects(text_rect(&frame, name)),
                        "{name} at {size:?}"
                    );
                }
                assert!(
                    ui.ctx
                        .read_response(egui::Id::unique("agent_nada_input"))
                        .is_none()
                );
                ui.click(text_rect(&frame, "Voorbeelden").center());
                let frame = ui.draw(vec![]);
                let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
                for label in [
                    "First Light (Fluit boven snaren)",
                    "Kruisklank (vier klanken vloeien samen)",
                    "Adem-reis (Reine klank)",
                    "Discipline (6 tegen 7)",
                    "Avondtrio (Kamerband)",
                ] {
                    assert!(
                        screen.contains_rect(text_rect(&frame, label)),
                        "{label} at {size:?}"
                    );
                }
                assert!(text_rects(&frame, "Inktstreek").is_empty());
            }
        }
    }

    #[test]
    fn info_button_toggles_and_preferences_round_trip() {
        let mut ui = TestUi::new();
        assert!(ui.studio.info_view);
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Info").center());
        ui.studio.prefs.organism_keys = true;
        let saved = serde_json::to_string(&ui.studio.prefs).unwrap();
        let loaded: Preferences = serde_json::from_str(&saved).unwrap();
        assert!(!loaded.info_view);
        assert!(loaded.organism_keys);
    }

    #[test]
    fn tijdskristal_lens_auditions_from_kweek_before_opening_a_document() {
        let mut ui = TestUi::new();
        ui.studio.switch_main_mode(MainMode::Kweek);
        assert!(ui.studio.doc.is_none());
        ui.studio.listen_lens(&HoverInfo {
            title: "Tijdskristal".into(),
            body: String::new(),
            tip: None,
            anchor_x: None,
            target: Some(LensTarget {
                kind: "orbit_rhythm".into(),
                channel: None,
                insert: None,
                installed: false,
            }),
        });
        assert!(ui.studio.audition.is(&AuditionOwner::Kweek));
        assert!(ui.studio.kweek_orbit_glass().is_some());

        let deadline = Instant::now() + Duration::from_secs(5);
        let frames = loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::Audition(Some(frames)) => Some(frames),
                _ => None,
            }) {
                break frames;
            }
            assert!(
                Instant::now() < deadline,
                "Tijdskristal did not produce audio"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        let phrase_frames =
            (crate::creative_preview::SKETCH_SECONDS * nada_core::SAMPLE_RATE) as usize;
        assert_eq!(frames.len(), 2 * phrase_frames);
        let (before, after) = frames.split_at(phrase_frames);
        for phrase in [before, after] {
            assert!(phrase.iter().flatten().any(|sample| sample.abs() > 0.001));
        }
        assert_ne!(before, after);
        let source = ui.studio.start_seed_project();
        let (candidate, orbit) = ui.studio.orbit_candidate(&source).unwrap();
        let engine = nada_core::Engine::prepare(
            &orbit.audible_project(candidate),
            std::path::Path::new("."),
            None,
        )
        .unwrap();
        let expected = crate::creative_preview::render_sketch(engine);
        assert!(after == expected.as_ref(), "Tijdskristal must play second");
        assert!(ui.studio.doc.is_none());
    }

    #[test]
    fn tijdskristal_lens_cues_the_new_sam_before_the_original_pickup() {
        let mut ui = crate::test_ui::TestUi::new();
        let base = ui.open_empty_project();
        let project = Project::parse(
            "order=['keys']\n[tracks.keys.instrument]\nkind='synth'\n\
                 [[tracks.keys.clips]]\nkind='notes'\nstart_beats=8\nlength_beats=4\n\
                 notes='1 C4+12c 0.5 0.8'",
        )
        .unwrap();
        let track = Channel::Track("keys".into());
        ui.studio.doc = Some(Arc::new(base.with_project(project)));
        ui.studio.main_mode = MainMode::Studio;
        ui.studio.select(track.clone(), Some(0));
        ui.studio.listen_lens(&HoverInfo::device(
            track,
            None,
            "orbit_rhythm",
            "Tijdskristal",
            None,
        ));
        let beat = ui.commands.try_iter().find_map(|command| match command {
            Command::PrepareEar { beat, .. } => Some(beat),
            _ => None,
        });
        assert_eq!(beat, Some(8.));
    }
}
