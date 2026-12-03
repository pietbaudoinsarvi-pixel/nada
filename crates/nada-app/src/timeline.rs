use super::*;
use crate::live_glow::{GlowTarget, MixerControl};
use crate::{
    model::{
        add_track, clip_range, device, remove_channel, rename_channel, set_start, trim_clip, unique,
    },
    panels::SoundDrag,
    rack::{setting, unit, value_at},
    spatial_ui::Axis,
};
use eframe::egui::{
    Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Painter, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, UiBuilder, pos2,
};
use nada_core::{
    SAMPLE_RATE,
    devices::Control,
    project::{AudioClip, Bus, Device, Pad, Section, Setting, TidePoint, resolve_target},
};

const HEADER: f32 = 211.;
pub(crate) const STUDIO_VIEW_HEADER_HEIGHT: f32 = 49.;
const LANE: f32 = 60.;
const SECTION: f32 = 27.;
const RULER: f32 = 27.;
const TIDE_LANE: f32 = 63.;
const TIDE_ALIEN: Color32 = NEON;

struct AscentPreset {
    title: &'static str,
    help: &'static str,
    level: AscentLevel,
    points: [(f64, f64, bool); 5],
}

const ASCENT_PRESETS: [AscentPreset; 3] = [
    AscentPreset {
        title: "Hele reis",
        help: "Begin laag. Bouw breed op en laat de klank in één keer landen.",
        level: AscentLevel::OpenStem,
        points: [
            (0., 0.10, false),
            (0.25, 0.38, false),
            (0.65, 0.91, false),
            (0.78, 0.16, true),
            (1., 0.06, false),
        ],
    },
    AscentPreset {
        title: "Diepe landing",
        help: "Laat de volle samenklank zakken naar een lange, diepe grond.",
        level: AscentLevel::VasteGrond,
        points: [
            (0., 0.72, false),
            (0.23, 0.63, false),
            (0.50, 0.40, false),
            (0.62, 0.08, true),
            (1., 0.03, false),
        ],
    },
    AscentPreset {
        title: "Stille piek",
        help: "Klim langzaam naar één heldere piek en laat daar de ruimte openvallen.",
        level: AscentLevel::StilleRuimte,
        points: [
            (0., 0.19, false),
            (0.52, 0.36, false),
            (0.80, 0.96, false),
            (0.83, 0.04, true),
            (1., 0., false),
        ],
    },
];

impl AscentPreset {
    fn apply(&self, project: &mut Project, span: f64) {
        set_project_ascent(project, self.level);
        project.light = self.level.profile().preferred_light;
        project.warp = 0.;
        project.tide = self
            .points
            .map(|(at, value, snap)| TidePoint {
                beat: at * span.max(32.),
                value,
                snap,
            })
            .into();
    }
}

#[derive(Clone, Copy)]
enum Edge {
    Move,
    Repeat,
    Left,
    Right,
}

#[derive(Clone)]
pub struct Gesture {
    kind: DragKind,
    edge: Edge,
    origin: Pos2,
    start: f64,
    end: f64,
}
#[derive(Clone)]
enum DragKind {
    Clip(String, usize),
    Section(String),
    Loop,
}
pub struct AutomationDrag {
    lane: (Channel, String),
    index: usize,
    origin: (f64, Setting),
}

/// A fade handle in flight: which clip, which end, and the length it started from.
pub struct FadeDrag {
    track: String,
    index: usize,
    out: bool,
    origin_ms: f64,
}

/// Where the track lanes were last drawn, so a file dropped on the window finds its place.
pub struct DropZone {
    rows: Vec<(Rect, String)>,
    x0: f32,
    zoom: f32,
}

impl DropZone {
    pub fn place(&self, at: Pos2) -> Option<(String, f64)> {
        let (_, track) = self.rows.iter().find(|(rect, _)| rect.contains(at))?;
        Some((track.clone(), f64::from((at.x - self.x0) / self.zoom)))
    }
}

/// What a dragged number did this frame.
enum Nudge {
    None,
    Preview(f64),
    Commit(f64),
}

/// A number dragged sideways, heard while it moves and saved once on release.
fn nudge(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    suffix: &str,
) -> Nudge {
    let id = Id::unique(key);
    let mut shown = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    let response = ui.add(
        egui::DragValue::new(&mut shown)
            .range(range)
            .speed(speed)
            .max_decimals(2)
            .suffix(suffix),
    );
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, shown));
        return if shown == value {
            Nudge::None
        } else {
            Nudge::Preview(shown)
        };
    }
    ui.data_mut(|d| d.remove::<f64>(id));
    if (response.drag_stopped() || response.changed()) && shown != value {
        Nudge::Commit(shown)
    } else {
        Nudge::None
    }
}

struct Chart {
    area: Rect,
    body: Rect,
    x0: f32,
    beats: f32,
    scroll: f32,
}

impl Chart {
    fn x(&self, beat: f64) -> f32 {
        (beat as f32 * self.beats).mul_add(1., self.x0)
    }
    fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.x0) / self.beats)
    }
    fn row(&self, y: f32, height: f32) -> Rect {
        Rect::from_min_size(
            pos2(self.area.left(), self.body.top() + y - self.scroll),
            vec2(self.area.width(), height),
        )
    }
}

impl Studio {
    pub fn studio_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        match self.view {
            View::Arrangement => self.arrangement(ui, doc),
            View::Field => {
                self.drop_zone = None;
                self.view_header(ui, doc, None);
                self.field_view(ui, doc);
            }
            View::Mixer => {
                self.drop_zone = None;
                self.view_header(ui, doc, None);
                self.mixer_view(ui, doc);
            }
        }
    }

    pub(super) fn set_studio_view(&mut self, view: View) {
        self.view = view;
    }

    fn mixer_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let heard = self.heard_document(doc);
        self.feed_meters();
        let actions = mixer::draw_mixer_with_info(
            ui,
            &doc.project,
            mixer::MixerView {
                placement: heard.as_ref().map(|d| &d.project),
                selected: self.track.as_ref(),
                armed: self.armed.as_deref(),
                lights: ControlLights::new(&self.live_glow, self.prefs.reduced_motion),
                read_only: self.live_agent_draft.is_some(),
            },
            &mut self.meters,
            &mut self.hover_info,
        );
        for action in actions {
            match &action {
                mixer::MixerAction::ToggleArm(name) => {
                    self.armed = (self.armed.as_ref() != Some(name)).then(|| name.clone());
                }
                mixer::MixerAction::OpenRichting(name) => self.open_richting(name),
                mixer::MixerAction::SelectTrack(name) => {
                    self.select(Channel::Track(name.clone()), None);
                }
                mixer::MixerAction::SelectChannel(channel) => {
                    self.select(channel.clone(), None);
                }
                mixer::MixerAction::PreviewPan(Channel::Track(_), _)
                | mixer::MixerAction::CommitPan(Channel::Track(_), _) => {
                    if let Some(heard) = &heard {
                        let mut project = heard.project.clone();
                        if action.apply(&mut project) {
                            self.edit_heard_project(heard, project, !action.is_preview());
                        }
                    }
                }
                _ => {
                    let mut project = doc.project.clone();
                    if action.apply(&mut project) {
                        if action.is_preview() {
                            self.preview(doc, || project);
                        } else {
                            self.edit(doc, project);
                        }
                    }
                }
            }
        }
    }

    fn kamerband_menu(&mut self, ui: &mut Ui) {
        const HELP: &str = "Zet de band samen in één ruimte en luister in PROEF hoe de ruimte meebeweegt met de hoofdpartij.";
        let menu = ui
            .add_enabled_ui(self.can_offer_kamerband(), |ui| {
                ui.keycap_menu(small("Kamerband"), |ui| {
                    for feel in RoomFeel::ALL {
                        let key =
                            ui.add(Keycap::new(feel.label_nl()).left().min_size(vec2(145., 0.)));
                        self.note_lens_family(&key, feel.label_nl(), feel.help_nl(), "room");
                        if key.clicked() {
                            self.offer_kamerband(ui.ctx(), feel);
                            ui.close();
                        }
                        if !self.info_view {
                            key.on_hover_text(feel.help_nl());
                        }
                    }
                })
            })
            .inner;
        spotlight(ui, SpotlightTarget::Kamerband, menu.response.rect);
        self.note_hover(&menu.response, "Kamerband", HELP, None);
        if !self.info_view {
            menu.response.on_hover_text(HELP);
        }
    }

    /// The studio header: the piece's name, the Arrangement and Mixer switch, and the
    /// arrangement's own few controls.
    fn view_header(&mut self, ui: &mut Ui, doc: &Arc<Document>, zoom_slider: Option<&mut f32>) {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 5))
            .show(ui, |ui| {
                ui.set_min_height(STUDIO_VIEW_HEADER_HEIGHT - 10.);
                ui.spacing_mut().item_spacing = vec2(7., 4.);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Label::new(strong(title(doc), 20.)).truncate());
                    ui.add_space(9.);
                    let field_label = if !doc.project.links.is_empty() {
                        format!("Klankveld · {}", doc.project.links.len())
                    } else if doc.project.field_gravity > 0.0 {
                        "Klankveld ●".into()
                    } else {
                        "Klankveld".into()
                    };
                    for (text, view) in [
                        ("Tijdlijn", View::Arrangement),
                        (field_label.as_str(), View::Field),
                        ("Mixer", View::Mixer),
                    ] {
                        let response = tab(ui, text, self.view == view);
                        let (title, body) = match view {
                            View::Arrangement => ("Tijdlijn", "Plaats en verplaats noten- en audioclips in de tijd."),
                            View::Field => ("Klankveld", "Laat sporen elkaars klank en ritme beïnvloeden door ze te verbinden of dichter bij elkaar te brengen."),
                            View::Mixer => ("Mixer", "Geef elk spoor zijn plek met niveau, plaats in stereo en de hoeveelheid gedeeld effect."),
                        };
                        spotlight(ui, match view {
                            View::Mixer => SpotlightTarget::Mixer,
                            View::Field => SpotlightTarget::Klankveld,
                            View::Arrangement => SpotlightTarget::Tijdlijn,
                        }, response.rect);
                        self.note_hover(&response, title, body, Some("M wisselt van weergave."));
                        if response.clicked() {
                            self.set_studio_view(view);
                        }
                    }
                    ui.add_space(4.);
                    let songkits = ui
                        .add(
                            Keycap::new(
                                strong("Zielen", 12.)
                                    .color(if self.songkits_open { INK } else { STEEL_SPECULAR }),
                            ).selected(self.songkits_open).accent(if self.songkits_open { GOLD } else { STEEL_SPECULAR }),
                        );
                    self.note_hover(&songkits, "Zielen", "Combineer muzikale bouwstenen uit maximaal drie kits. Kies welke lagen hun ritme, klank en beweging bijdragen.", None);
                    if songkits.clicked() {
                        self.songkits_open = !self.songkits_open;
                    }
                    ui.add_space(4.);
                    let mastering = self.master_job.is_some();
                    let master = ui.add_enabled_ui(!mastering && self.live_agent_draft.is_none(), |ui| {
                        ui.keycap_menu(
                            strong(
                                if mastering { "Mastering…" } else { "AI Master" },
                                12.5,
                            )
                            .color(if mastering { GOLD } else { STEEL_SPECULAR }),
                            |ui| {
                                ui.label(label("ADAPTIVE MASTERING"));
                                for style in nada_core::master::MasterStyle::ALL {
                                    let text = format!("{}  ({})", style.label(), style.subtitle());
                                    if ui.keycap(text).clicked() {
                                        self.run_ai_master(ui.ctx(), doc, style);
                                        ui.close();
                                    }
                                }
                            },
                        )
                        .response
                        .on_hover_text(
                            "Beluister je mix vóór en na mastering. Vergelijk luidheid, pieken en stereobreedte.",
                        );
                    });
                    spotlight(ui, SpotlightTarget::AiMaster, master.response.rect);
                    if self.view == View::Mixer {
                        self.mix_breath_keycap(ui, "Klankbalans");
                        self.kamerband_menu(ui);
                    }
                });
                if let Some(zoom_slider) = zoom_slider {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(small("Zoom"));
                        ui.spacing_mut().slider_width = 86.;
                        ui.add(
                            egui::Slider::new(zoom_slider, 6.0..=400.)
                                .logarithmic(true)
                                .show_value(false),
                        )
                        .on_hover_text(
                            "Horizontal zoom · Ctrl+wheel, drag ruler down/up, +/-, Z/X, Ctrl+0 reset",
                        );
                        self.alive_pill(ui, doc);
                        self.tide_pill(ui, doc);
                        self.warp_pill(ui, doc);
                        if action(ui, "Volg", self.follow && !self.follow_suspended)
                            .on_hover_text("Follow playback by pages · Ctrl+Shift+F")
                            .clicked()
                        {
                            self.follow = !self.follow || self.follow_suspended;
                            self.follow_suspended = false;
                        }
                        let add = ui.keycap_menu("+ Spoor", |ui| {
                            for (label, base, instrument) in [
                                (
                                    "Gitaar (Midwest Emo of tokkelsnaren)",
                                    "guitar",
                                    Some(device("guitar", &doc.project.sounds)),
                                ),
                                (
                                    "Bamboefluit",
                                    "bansuri",
                                    Some(device("bansuri", &doc.project.sounds)),
                                ),
                                (
                                    "Slagwerk (emo, pop of diepe trommen)",
                                    "kit",
                                    Some(device("kit", &doc.project.sounds)),
                                ),
                                (
                                    crate::display_nl::KRUISKLANK,
                                    "chimera",
                                    Some(device("chimera", &doc.project.sounds)),
                                ),
                                (
                                    "Levend slagwerk",
                                    "kala",
                                    Some(device("kala", &doc.project.sounds)),
                                ),
                                (
                                    "Brede, gelaagde toetsen",
                                    "keys",
                                    Some(device("synth", &doc.project.sounds)),
                                ),
                                ("Opnamespoor", "audio", None),
                            ] {
                                if ui.keycap(label).clicked() {
                                    let mut project = doc.project.clone();
                                    let name = add_track(&mut project, base, instrument);
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            ui.keycap_menu("Mathrock en Midwest Emo", |ui| {
                                for (lbl, tip, style) in [
                                    (
                                        "Bijtende muur van gitaarakkoorden",
                                        "Open gitaarsnaren schuren tegen het akkoord. De versterker en een randje roest geven de aanslag beet.",
                                        nada_core::rigs::EmoRigStyle::MidwestEmoWall,
                                    ),
                                    (
                                        "Fonkelende open akkoorden",
                                        "Een warme buizenklank laat de open negens fonkelen. Herinnering verzacht de herhaling.",
                                        nada_core::rigs::EmoRigStyle::FacgceTwinkle,
                                    ),
                                    (
                                        "Muur van boventonen",
                                        "Een diepe ondertoon draagt de boventonen van een breed akkoord. Spiegelbeeld keert de aanslag om.",
                                        nada_core::rigs::EmoRigStyle::AnalogOvertoneNeural,
                                    ),
                                ] {
                                    if ui.keycap(lbl).on_hover_text(tip).clicked() {
                                        let mut project = doc.project.clone();
                                        let name = nada_core::rigs::add_emo_rig(&mut project, style);
                                        self.select(Channel::Track(name), None);
                                        self.edit(doc, project);
                                        ui.close();
                                    }
                                }
                            });
                            ui.keycap_menu("Ritme en chaos", |ui| {
                                if ui
                                    .keycap("Handtrommels en kleipot")
                                    .on_hover_text(
                                        "Lage en hoge trommels, aardewerk en een actieve ritmelaag bewegen samen door het klankveld.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                                        &mut project,
                                        nada_core::rigs::PercEnsembleStyle::IndianSacredEnsemble,
                                    );
                                    self.select(Channel::Track(a.clone()), None);
                                    self.edit(doc, project);
                                    self.notice(format!(
                                        "Handtrommels en kleipot toegevoegd ({a} ↔ {b})"
                                    ));
                                    ui.close();
                                }
                                if ui
                                    .keycap("Zwerm van vel en glas")
                                    .on_hover_text(
                                        "Zes onderling verbonden slagen verschuiven van velklank naar donker glas, met een korrelige echo.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                                        &mut project,
                                        nada_core::rigs::PercEnsembleStyle::TransformingNeuralSwarm,
                                    );
                                    self.select(Channel::Track(a.clone()), None);
                                    self.edit(doc, project);
                                    self.notice(format!(
                                        "Zwerm van vel en glas toegevoegd ({a} ↔ {b})"
                                    ));
                                    ui.close();
                                }
                                if ui
                                    .keycap("Studiokit met ruimteklank")
                                    .on_hover_text(
                                        "Kick, snare en hi-hat met een tweede spoor voor de ruimteklank. Beide bewegen samen door het Klankveld.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                                        &mut project,
                                        nada_core::rigs::PercEnsembleStyle::WesternStudioKit,
                                    );
                                    self.select(Channel::Track(a.clone()), None);
                                    self.edit(doc, project);
                                    self.notice(format!(
                                        "Studiokit met ruimteklank toegevoegd ({a} ↔ {b})"
                                    ));
                                    ui.close();
                                }
                                if ui
                                    .keycap("Percussie van kwik en glas")
                                    .on_hover_text(
                                        "Kwikdruppels, brekend glas en lage schokken met een tweede laag die de slagen laat verschuiven.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                                        &mut project,
                                        nada_core::rigs::PercEnsembleStyle::AlienShotEnsemble,
                                    );
                                    self.select(Channel::Track(a.clone()), None);
                                    self.edit(doc, project);
                                    self.notice(format!(
                                        "Percussie van kwik en glas toegevoegd ({a} ↔ {b})"
                                    ));
                                    ui.close();
                                }
                            });
                            ui.keycap_menu("Organische onderlagen", |ui| {
                                if ui
                                    .keycap("Zachte onderlaag met mos en meeklinkend hout")
                                    .on_hover_text(
                                        "Vier klanken veranderen langzaam van verhouding, met mos langs de randen en hout dat meeklinkt.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let name = nada_core::cadence::add_organic_underlayer(
                                        &mut project,
                                        nada_core::cadence::UnderlayerStyle::LivingBed,
                                    );
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                                if ui
                                    .keycap("Zachte houten ritmelaag")
                                    .on_hover_text(
                                        "Zachte houttikjes reizen onder je vaste drumritme van links naar rechts.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let name = nada_core::cadence::add_organic_underlayer(
                                        &mut project,
                                        nada_core::cadence::UnderlayerStyle::GhostKala,
                                    );
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                            });
                            ui.keycap_menu("Spraakritme", |ui| {
                                let bars = ((doc.end / bar_beats(&doc.project)).ceil() as usize)
                                    .clamp(8, 32);
                                let bpb = bar_beats(&doc.project);
                                if ui
                                    .keycap("Diepe stiltes")
                                    .on_hover_text(
                                        "Laat de Stijgboog op de stiltes omslaan.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let a = nada_core::cadence::from_profile(
                                        nada_core::cadence::SpeechProfile::Osho,
                                        bars,
                                        bpb,
                                    );
                                    nada_core::cadence::apply_pauses_to_tide(&mut project, &a, true);
                                    self.show_tide = true;
                                    self.edit(doc, project);
                                    self.notice("Diepe stiltes op de Stijgboog gezet");
                                    ui.close();
                                }
                                if ui
                                    .keycap("Geaarde hartslag")
                                    .on_hover_text(
                                        "Hoor hoe een lage, rustige spreekstem een percussielaag draagt.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let a = nada_core::cadence::from_profile(
                                        nada_core::cadence::SpeechProfile::Sadhguru,
                                        bars,
                                        bpb,
                                    );
                                    let name = nada_core::cadence::add_cadence_track(
                                        &mut project,
                                        &a,
                                        nada_core::cadence::CadenceTarget::Kala,
                                        "hartslag",
                                    );
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                                if ui
                                    .keycap("Golvende adem")
                                    .on_hover_text(
                                        "Een zangerig spreekritme klinkt als vloeiende bamboefluit.",
                                    )
                                    .clicked()
                                {
                                    let mut project = doc.project.clone();
                                    let a = nada_core::cadence::from_profile(
                                        nada_core::cadence::SpeechProfile::Maharishi,
                                        bars,
                                        bpb,
                                    );
                                    let name = nada_core::cadence::add_cadence_track(
                                        &mut project,
                                        &a,
                                        nada_core::cadence::CadenceTarget::Bansuri,
                                        "golvende_adem",
                                    );
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                            });
                            ui.separator();
                            if ui.keycap("Gedeeld effectspoor").clicked() {
                                let mut project = doc.project.clone();
                                let name = unique("return", |n| project.returns.contains_key(n));
                                project.returns.insert(name.clone(), Bus::default());
                                if !project.return_order.is_empty() {
                                    project.return_order.push(name.clone());
                                }
                                self.select(Channel::Return(name), None);
                                self.edit(doc, project);
                                ui.close();
                            }
                        });
                        if let Some(sound) = add.response.dnd_release_payload::<SoundDrag>() {
                            self.drop_sound(doc, &sound.0, None, None);
                        }
                        add.response
                            .on_hover_text("Add a track or drop a sound here to make a sampler");
                        ui.add_enabled_ui(self.can_offer_vormgever(doc), |ui| {
                            let menu=ui.keycap_menu(strong("Vormgever", 12.).color(STEEL_SPECULAR), |ui| {
                                for shape in nada_core::arranger::VormBoog::ALL {
                                    let key=ui.keycap(shape.label_nl());
                                    self.note_lens_family(&key,shape.label_nl(),shape.help_nl(),"shape");
                                    if key.on_hover_text(shape.help_nl()).clicked() {
                                        self.offer_vormgever(ui.ctx(), shape);
                                        self.show_tide = true;
                                        ui.close();
                                    }
                                }
                            })
                            .response
                            .on_hover_text("Maak van je partijen een heel stuk en beluister de vorm in PROEF.");
                            spotlight(ui, SpotlightTarget::Vormgever, menu.rect);
                            self.note_lens_family(&menu,"Vormgever","Geef je partijen samen een spanningsboog.","shape");
                        });
                    });
                }
            });
    }

    /// Optional continuous Structure ↔ Chaos warp pill (`project.warp` & `project.warp_bars`).
    fn warp_pill(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let id = egui::Id::unique("warp_pill");
        let held = ui.data(|d| d.get_temp::<[f64; 2]>(id));
        let warp = held.map_or(doc.project.warp, |[_, now]| now);
        let pct = (warp * 100.0).round() as u32;
        let (text, color) = if pct > 0 {
            (format!("Warp {pct}%"), TIDE_ALIEN)
        } else {
            ("Warp".into(), FAINT)
        };
        let r = ui
            .add(
                Keycap::new(strong(text, 12.).color(color))
                    .sense(Sense::click_and_drag()).selected(pct > 0),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text(
                "Laat het stuk uitwaaieren en terugkeren. Sleep opzij (0–100%), dubbelklik om uit te zetten of klik rechts voor het tempo.",
            );
        let with = |w: f64, bars: Option<f64>| {
            let mut project = doc.project.clone();
            project.warp = (w.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Some(b) = bars {
                project.warp_bars = b;
            }
            project
        };
        r.context_menu(|ui| {
            ui.label(label("WARP-TEMPO"));
            for (title, bars) in [
                ("Snel · 4 maten", 4.0),
                ("Ademend · 8 maten", 8.0),
                ("Traag · 16 maten", 16.0),
                ("Lange golf · 32 maten", 32.0),
            ] {
                let active_bars = (doc.project.warp_bars - bars).abs() < 0.1;
                let text = if active_bars {
                    format!("● {title}")
                } else {
                    title.to_owned()
                };
                if ui.keycap(text).clicked() {
                    let w = if doc.project.warp > 0.0 {
                        doc.project.warp
                    } else {
                        0.70
                    };
                    self.show_tide = true;
                    self.edit(doc, with(w, Some(bars)));
                    ui.close();
                }
            }
            if doc.project.warp > 0.0 {
                ui.separator();
                if ui.keycap("Warp uit (0%)").clicked() {
                    self.edit(doc, with(0.0, None));
                    ui.close();
                }
            }
        });
        if r.double_clicked() && doc.project.warp != 0.0 {
            ui.data_mut(|d| d.remove::<[f64; 2]>(id));
            self.edit(doc, with(0.0, None));
            return;
        }
        if r.clicked() && doc.project.warp == 0.0 {
            self.show_tide = true;
            self.edit(doc, with(0.70, None));
            return;
        }
        if r.dragged()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(pointer) = r.interact_pointer_pos()
        {
            let from = held.map_or(doc.project.warp, |[from, _]| from);
            let now = (from + f64::from(pointer.x - origin.x) / 220.0).clamp(0.0, 1.0);
            ui.data_mut(|d| d.insert_temp(id, [from, now]));
            if now > 0.0 {
                self.show_tide = true;
            }
            if (now * 100.0).round() as u32 != pct {
                self.preview(doc, || with(now, None));
            }
        }
        if r.drag_stopped() {
            ui.data_mut(|d| d.remove::<[f64; 2]>(id));
            let snapped = (warp * 100.0).round() / 100.0;
            if (snapped - doc.project.warp).abs() > 1e-9 {
                self.edit(doc, with(snapped, None));
            }
        }
    }

    fn tide_pill(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let active = doc.project.has_tide_or_warp();
        let shown = self.show_tide || active;
        let color = if active {
            TIDE_ALIEN
        } else if shown {
            GOLD
        } else {
            FAINT
        };
        let label = if active {
            let tide = if self.running && self.visuals.latest.frame != 0 {
                f64::from(self.visuals.latest.current_tide)
            } else {
                doc.project.tide_at_beat(self.position.beat)
            };
            let cur = (tide * 100.).round() as u32;
            format!("Stijgboog {cur}%")
        } else {
            "Stijgboog".into()
        };
        let r = ui
            .add(Keycap::new(strong(label, 12.).color(color)).selected(shown))
            .on_hover_text("Vorm de weg van vaste grond naar stille klank.");
        if r.clicked() {
            if !active && !self.show_tide {
                let mut project = doc.project.clone();
                ASCENT_PRESETS[0].apply(&mut project, doc.end);
                self.show_tide = true;
                self.edit(doc, project);
            } else {
                self.show_tide = !self.show_tide;
            }
        }
    }

    fn draw_tide_lane(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        grid: Rect,
        top: f32,
        height: f32,
    ) {
        let full = Rect::from_min_max(
            pos2(chart.area.left(), top),
            pos2(grid.right(), top + height),
        );
        let head = Rect::from_min_max(full.min, pos2(grid.left(), full.bottom()));
        let lane = Rect::from_min_max(pos2(grid.left(), top + 23.), full.max);
        let presets = Rect::from_min_max(pos2(grid.left(), top), pos2(full.right(), lane.top()));
        ui.painter_at(presets).rect_filled(presets, 0., PANEL);
        paint_brushed_surface(ui, presets, 0., 0.7, false);
        let mut chosen = None;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("stijgboog presets")
                .max_rect(presets.shrink2(vec2(7., 2.))),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(presets));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    for preset in &ASCENT_PRESETS {
                        if ui
                            .small_keycap(preset.title)
                            .on_hover_text(preset.help)
                            .clicked()
                        {
                            chosen = Some(preset);
                        }
                    }
                });
            },
        );
        if let Some(preset) = chosen {
            let mut project = doc.project.clone();
            preset.apply(&mut project, doc.end);
            self.edit(doc, project);
        }

        // Header label + quick presets
        let hp = ui.painter_at(head);
        hp.rect_filled(head, 0., PANEL);
        hp.hline(head.x_range(), head.bottom(), Stroke::new(1.0_f32, LINE));
        hp.vline(head.right(), head.y_range(), Stroke::new(1.0_f32, LINE));
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("tide_header")
                .max_rect(head.shrink2(vec2(9., 3.))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(strong("Stijgboog", 12.).color(NEON_BRIGHT));
                    if doc.project.warp > 0.0 {
                        ui.label(
                            RichText::new(format!(
                                "Warp {}% · {:.0}b",
                                (doc.project.warp * 100.0).round() as u32,
                                doc.project.warp_bars
                            ))
                            .size(10.5)
                            .color(GOLD),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if doc.project.has_tide_or_warp()
                            && ui
                                .small_keycap("×")
                                .on_hover_text("Wis de Stijgboog en zet Warp uit.")
                                .clicked()
                        {
                            let mut project = doc.project.clone();
                            project.tide.clear();
                            project.warp = 0.0;
                            self.show_tide = false;
                            self.edit(doc, project);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.;
                    ui.label(RichText::new("Vaste grond").size(10.).color(GOLD));
                    ui.label(RichText::new("Stille klank").size(10.).color(NEON_BRIGHT));
                });
            },
        );

        let p = ui.painter_at(lane);
        p.rect_filled(lane, 0., Color32::from_rgb(16, 18, 24));
        p.hline(
            lane.x_range(),
            lane.center().y,
            Stroke::new(1.0_f32, SOFT_LINE),
        );
        p.hline(lane.x_range(), lane.bottom(), Stroke::new(1.0_f32, LINE));

        let pad = 5.0_f32;
        let y_for = |val: f64| -> f32 {
            lane.bottom() - pad - (val.clamp(0.0, 1.0) as f32) * (lane.height() - 2.0 * pad)
        };
        let val_for = |y: f32| -> f64 {
            f64::from(((lane.bottom() - pad - y) / (lane.height() - 2.0 * pad)).clamp(0.0, 1.0))
        };
        let tide_color = |val: f64| theme::polarity(val as f32);

        // Draw luminous curve sampled across pixels (from drawn [[tide]] and/or continuous warp).
        let pts = &doc.project.tide;
        if doc.project.has_tide_or_warp() {
            let steps = ((lane.width() / 4.0).ceil() as usize).clamp(16, 480);
            let mut prev: Option<(Pos2, f64)> = None;
            for s in 0..=steps {
                let x = lane.left() + lane.width() * (s as f32 / steps as f32);
                let beat = chart.beat(x).max(0.0);
                let val = doc.project.tide_at_beat(beat);
                let pt = pos2(x, y_for(val));
                if let Some((a, av)) = prev {
                    let c = tide_color(0.5 * (av + val));
                    let fill = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 34);
                    p.add(egui::Shape::convex_polygon(
                        vec![a, pt, pos2(pt.x, lane.bottom()), pos2(a.x, lane.bottom())],
                        fill,
                        Stroke::NONE,
                    ));
                    p.line_segment([a, pt], Stroke::new(2.0_f32, c));
                }
                prev = Some((pt, val));
            }
            if self.running && self.visuals.latest.frame != 0 {
                let x = chart.x(self.position.beat);
                if lane.x_range().contains(x) {
                    let at = pos2(x, y_for(f64::from(self.visuals.latest.current_tide)));
                    let ink = theme::polarity(self.visuals.latest.current_tide);
                    p.circle_filled(at, 6., ink.gamma_multiply(0.25));
                    p.circle_filled(at, 2.8, ink);
                }
            }
            // Highlight hard threshold snaps with crisp vertical lines.
            for pt in pts.iter().filter(|pt| pt.snap) {
                let x = chart.x(pt.beat);
                if (lane.left()..=lane.right()).contains(&x) {
                    p.vline(
                        x,
                        lane.y_range(),
                        Stroke::new(1.2, GOLD.gamma_multiply(0.55)),
                    );
                }
            }
        } else {
            p.text(
                lane.center(),
                Align2::CENTER_CENTER,
                "Klik om de boog te vormen",
                FontId::proportional(11.5),
                FAINT,
            );
        }

        // Interactive node handles
        let mut node_handled = false;
        let mut toggle_snap: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        for (i, pt) in pts.iter().enumerate() {
            let center = pos2(chart.x(pt.beat), y_for(pt.value));
            if center.x < lane.left() - 10. || center.x > lane.right() + 10. {
                continue;
            }
            let hit = Rect::from_center_size(center, vec2(14., 14.));
            let r = ui
                .interact(hit, Id::unique(("tide_pt", i)), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(format!(
                    "Tel {:.1} · {}% · {} · Sleep om te verplaatsen",
                    pt.beat,
                    (pt.value * 100.).round() as u32,
                    if pt.snap {
                        "Drempel"
                    } else {
                        "Vloeiende overgang"
                    }
                ));
            let c = tide_color(pt.value);
            if pt.snap {
                p.circle_filled(center, 10., GOLD.gamma_multiply(0.24));
                let d = 5.5_f32;
                p.add(egui::Shape::convex_polygon(
                    vec![
                        pos2(center.x, center.y - d),
                        pos2(center.x + d, center.y),
                        pos2(center.x, center.y + d),
                        pos2(center.x - d, center.y),
                    ],
                    GOLD,
                    Stroke::new(1.2, INK),
                ));
                if center.x + 52. < lane.right() {
                    p.text(
                        pos2(center.x + 8., lane.top() + 2.),
                        Align2::LEFT_TOP,
                        "Drempel",
                        FontId::proportional(10.),
                        GOLD,
                    );
                }
            } else {
                p.circle(center, 4.5, c, Stroke::new(1.2, INK));
            }
            if r.drag_started() {
                self.tide_drag = Some(i);
                node_handled = true;
            }
            if r.dragged()
                && self.tide_drag == Some(i)
                && let Some(pos) = r.interact_pointer_pos()
            {
                node_handled = true;
                let mut project = doc.project.clone();
                let lo = i
                    .checked_sub(1)
                    .map_or(0.0, |k| project.tide[k].beat + 0.25);
                let hi = project
                    .tide
                    .get(i + 1)
                    .map_or(f64::INFINITY, |p| p.beat - 0.25);
                let beat = self.beat(chart.beat(pos.x)).clamp(lo, hi.max(lo));
                let val = (val_for(pos.y) * 100.0).round() / 100.0;
                project.tide[i].beat = beat;
                project.tide[i].value = val;
                self.preview(doc, || project);
            }
            if r.drag_stopped() && self.tide_drag == Some(i) {
                node_handled = true;
                self.tide_drag = None;
                if let Some(pos) = r.interact_pointer_pos() {
                    let mut project = doc.project.clone();
                    let lo = i
                        .checked_sub(1)
                        .map_or(0.0, |k| project.tide[k].beat + 0.25);
                    let hi = project
                        .tide
                        .get(i + 1)
                        .map_or(f64::INFINITY, |p| p.beat - 0.25);
                    project.tide[i].beat = self.beat(chart.beat(pos.x)).clamp(lo, hi.max(lo));
                    project.tide[i].value = (val_for(pos.y) * 100.0).round() / 100.0;
                    self.edit(doc, project);
                }
            }
            r.context_menu(|ui| {
                let text = if pt.snap {
                    "Maak vloeiend"
                } else {
                    "Maak een drempel"
                };
                if ui.keycap(text).clicked() {
                    toggle_snap = Some(i);
                    ui.close();
                }
                if ui.keycap("Wis punt").clicked() {
                    delete_idx = Some(i);
                    ui.close();
                }
            });
        }
        if let Some(i) = toggle_snap {
            let mut project = doc.project.clone();
            if let Some(pt) = project.tide.get_mut(i) {
                pt.snap = !pt.snap;
                self.edit(doc, project);
            }
            return;
        }
        if let Some(i) = delete_idx {
            let mut project = doc.project.clone();
            if i < project.tide.len() {
                project.tide.remove(i);
                self.edit(doc, project);
            }
            return;
        }

        // Click empty Tide lane space to add a new point.
        let bg = ui.interact(lane, Id::unique("tide_lane_bg"), Sense::click());
        if !node_handled
            && bg.clicked()
            && let Some(pos) = bg.interact_pointer_pos()
        {
            let beat = self.beat(chart.beat(pos.x)).max(0.0);
            let value = (val_for(pos.y) * 100.0).round() / 100.0;
            let snap = ui.input(|i| i.modifiers.shift);
            let mut project = doc.project.clone();
            if project.tide.iter().all(|p| (p.beat - beat).abs() > 0.05) {
                project.tide.push(TidePoint { beat, value, snap });
                project.tide.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                self.edit(doc, project);
            }
        }
    }

    /// One quiet pill for `project.alive`: drag sideways and every loop repeat after
    /// the first breathes a little differently. Previews while held, one undo step.
    fn alive_pill(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let id = egui::Id::unique("alive_pill");
        // Where the drag began and where it is now. Measured from the press, so a
        // second layout pass in the same frame cannot count the motion twice.
        let held = ui.data(|d| d.get_temp::<[f64; 2]>(id));
        let alive = held.map_or(doc.project.alive, |[_, now]| now);
        let percent = (alive * 100.).round();
        let (text, color) = if percent > 0. {
            (format!("Alive {percent}%"), GOLD)
        } else {
            ("Levend".into(), FAINT)
        };
        let r = ui
            .add(
                Keycap::new(strong(text, 12.).color(color))
                    .sense(Sense::click_and_drag()),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text(
                "Living loops · drag sideways so every repeat breathes a little differently · double-click to reset",
            );
        let with = |alive: f64| {
            let mut project = doc.project.clone();
            project.alive = (alive * 100.).round() / 100.;
            project
        };
        if r.double_clicked() && doc.project.alive != 0. {
            ui.data_mut(|d| d.remove::<[f64; 2]>(id));
            self.edit(doc, with(0.));
            return;
        }
        if r.dragged()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(pointer) = r.interact_pointer_pos()
        {
            let from = held.map_or(doc.project.alive, |[from, _]| from);
            let now = (from + f64::from(pointer.x - origin.x) / 240.).clamp(0., 1.);
            ui.data_mut(|d| d.insert_temp(id, [from, now]));
            if (now * 100.).round() != percent {
                self.preview(doc, || with(now));
            }
        }
        if r.drag_stopped() {
            ui.data_mut(|d| d.remove::<[f64; 2]>(id));
            let snapped = (alive * 100.).round() / 100.;
            if (snapped - doc.project.alive).abs() > 1e-9 {
                self.edit(doc, with(snapped));
            }
        }
    }

    pub fn arrangement(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let mut zoom_slider = self.zoom;
        self.view_header(ui, doc, Some(&mut zoom_slider));
        let audio_selected: Vec<(String, usize)> = self
            .clips_selected
            .iter()
            .filter(|(track, i)| {
                matches!(
                    doc.project.tracks.get(track).and_then(|t| t.clips.get(*i)),
                    Some(Clip::Audio(_))
                )
            })
            .cloned()
            .collect();
        let full = ui.available_rect_before_wrap();
        let mut area = full;
        if (1..=2).contains(&audio_selected.len()) && self.clips_selected.len() <= 2 {
            area.max.y -= 40.;
            let strip = Rect::from_min_max(pos2(full.left(), area.bottom()), full.max);
            ui.scope_builder(
                UiBuilder::new().max_rect(strip).id_salt("clip_inspector"),
                |ui| self.clip_inspector(ui, doc, &audio_selected),
            );
        }
        let show_sections = self.pulse || !doc.project.sections.is_empty();
        let section_h = if show_sections { SECTION } else { 0. };
        let show_tide = self.show_tide || doc.project.has_tide_or_warp();
        let tide_h = if show_tide { TIDE_LANE } else { 0. };
        let w = area.width();
        let h = area.height();
        if w < HEADER + 55. || h < section_h + RULER + tide_h + 30. {
            return;
        }
        let channels: Vec<_> = doc
            .project
            .order
            .iter()
            .cloned()
            .map(Channel::Track)
            .chain(doc.project.ordered_returns().cloned().map(Channel::Return))
            .chain([Channel::Master])
            .collect();
        let row_h = self.track_height;
        let diff = self
            .pending_change
            .as_ref()
            .filter(|_| self.live_agent_draft.is_none())
            .map(|change| &change.diff);
        let proof_targets = diff
            .into_iter()
            .flat_map(|diff| diff.tracks_modified.iter().chain(&diff.tracks_removed))
            .cloned()
            .collect::<BTreeSet<_>>();
        let proof_inset = |channel: &Channel| {
            if matches!(channel, Channel::Track(name) if proof_targets.contains(name)) {
                15.
            } else {
                0.
            }
        };
        let mut rows = Vec::with_capacity(channels.len());
        let mut total = 0.;
        for channel in channels {
            let automation = self
                .automation
                .iter()
                .filter(|(track, _)| track == &channel)
                .count();
            let height = row_h
                + proof_inset(&channel)
                + doc
                    .clip_layer_count
                    .get(channel.name())
                    .copied()
                    .unwrap_or(0) as f32
                    * 12.;
            rows.push((channel, total, automation, height));
            total += height + automation as f32 * LANE;
        }
        let body = Rect::from_min_max(
            pos2(area.left(), area.top() + section_h + RULER + tide_h),
            area.max - vec2(10., 16.),
        );
        let grid = Rect::from_min_max(pos2(body.left() + HEADER, body.top()), body.max);
        let bar = bar_beats(&doc.project);
        let pointer = ui.ctx().pointer_hover_pos().filter(|p| area.contains(*p));
        self.timeline_pivot = pointer.map_or(grid.width() * 0.5, |p| {
            (p.x - grid.left()).clamp(0., grid.width())
        });
        if zoom_slider != self.zoom {
            self.zoom_at(zoom_slider / self.zoom, self.timeline_pivot);
        }
        // Ableton Live hand-pan: Middle-mouse drag OR Ctrl+Alt+Left-drag anywhere on the canvas.
        let (mid_down, ctrl_alt_primary, ptr_delta, primary_down) = ui.input(|i| {
            (
                i.pointer.middle_down(),
                i.pointer.primary_down()
                    && (i.modifiers.ctrl || i.modifiers.command)
                    && i.modifiers.alt,
                i.pointer.delta(),
                i.pointer.primary_down(),
            )
        });
        if (mid_down || ctrl_alt_primary) && (pointer.is_some() || self.hand_pan) {
            self.hand_pan = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if ptr_delta != Vec2::ZERO {
                self.follow_suspended = true;
                self.timeline_scroll -= ptr_delta;
            }
        } else if !mid_down && !primary_down {
            self.hand_pan = false;
        }
        if pointer.is_some() {
            let (scroll, modifiers, zoom_delta) =
                ui.input(|i| (i.smooth_scroll_delta(), i.modifiers, i.zoom_delta()));
            let zoom_gesture = (zoom_delta - 1.).abs() > 1e-4;
            if modifiers.ctrl || modifiers.command || zoom_gesture {
                let factor = if zoom_gesture {
                    zoom_delta
                } else if scroll.y != 0. {
                    (scroll.y * 0.003).exp()
                } else {
                    1.
                };
                if (factor - 1.).abs() > 1e-4 {
                    self.zoom_at(factor, self.timeline_pivot);
                }
            } else if modifiers.alt && scroll.y != 0. {
                // Ableton Live: Alt+wheel zooms track height vertically.
                let before = self.track_height;
                self.track_height = (before * (scroll.y * 0.0035).exp()).clamp(30., 110.);
                let py = pointer
                    .map(|p| (p.y - body.top()).clamp(0., body.height()))
                    .unwrap_or(0.);
                self.timeline_scroll.y =
                    ((self.timeline_scroll.y + py) * self.track_height / before - py).max(0.);
            } else if scroll != Vec2::ZERO {
                self.follow_suspended = true;
                if modifiers.shift {
                    self.timeline_scroll.x -= scroll.y + scroll.x;
                } else {
                    self.timeline_scroll.x -= scroll.x;
                    self.timeline_scroll.y -= scroll.y;
                }
            }
        }
        if self.running && self.follow && !self.follow_suspended && self.arrange_gesture.is_none() {
            let play = self.position.beat as f32 * self.zoom;
            if play < self.timeline_scroll.x || play >= self.timeline_scroll.x + grid.width() {
                self.timeline_scroll.x = (play / grid.width()).floor() * grid.width();
            }
        }
        let max_x = ((doc.end + 4. * bar).min(1.0e9) as f32 * self.zoom - grid.width()).max(0.);
        let max_y = (total - body.height()).max(0.);
        self.timeline_scroll.x = self.timeline_scroll.x.clamp(0., max_x);
        if let Some(target) = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<String>(Id::unique("journey_scroll_track")))
            && let Some((_, top, _, height)) = rows.iter().find(|(ch, ..)| ch.name() == target)
            && (*top < self.timeline_scroll.y
                || top + height > self.timeline_scroll.y + body.height())
        {
            self.timeline_scroll.y = (*top - 0.35 * body.height()).max(0.);
        }
        self.timeline_scroll.y = self.timeline_scroll.y.clamp(0., max_y);
        let chart = Chart {
            area,
            body,
            x0: grid.left() - self.timeline_scroll.x,
            beats: self.zoom,
            scroll: self.timeline_scroll.y,
        };

        let p = ui.painter_at(area);
        p.rect_filled(grid, 0., FIELD);
        p.rect_filled(
            Rect::from_min_max(area.min, pos2(grid.left(), body.bottom())),
            0.,
            PANEL,
        );
        p.vline(grid.left(), area.y_range(), Stroke::new(1.0_f32, LINE));
        let mut body_ui = ui.new_child(UiBuilder::new().id_salt("track_rows").max_rect(body));
        body_ui.set_clip_rect(body);
        let grid_painter = ui.painter_at(grid);
        self.draw_time_grid(&grid_painter, &chart, grid, bar, doc.project.tempo_bpm);

        let target = self.arrange_gesture.as_ref().and_then(|drag| {
            let pointer = ui
                .ctx()
                .pointer_interact_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))?;
            Some(self.drag_target(
                doc,
                &chart,
                &rows,
                drag,
                pointer,
                ui.input(|i| i.modifiers.alt),
            ))
        });
        if show_sections {
            self.sections(ui, doc, &chart, grid, target);
        } else {
            self.tracks_corner(ui, &chart);
        }
        self.ruler(
            ui,
            &chart,
            grid,
            bar,
            doc.project.tempo_bpm,
            target,
            section_h,
        );
        if show_tide {
            self.draw_tide_lane(
                ui,
                doc,
                &chart,
                grid,
                area.top() + section_h + RULER,
                tide_h,
            );
        }

        let mut clip_hits = Vec::new();
        let mut drop_rows = Vec::new();
        let heard = self.heard_document(doc);
        for (channel, y, automation, height) in &rows {
            let inset = proof_inset(channel);
            let row = chart.row(*y + inset, *height - inset);
            if !Rect::from_min_size(
                row.min,
                vec2(row.width(), row.height() + *automation as f32 * LANE),
            )
            .intersects(body)
            {
                continue;
            }
            let header = Rect::from_min_max(row.min, pos2(grid.left(), row.top() + row_h));
            if header.intersects(body) {
                self.track_header(&mut body_ui, doc, heard.as_ref(), channel, header);
            }
            if let Channel::Track(name) = channel {
                drop_rows.push((row.intersect(body), name.clone()));
            }
            let track_grid = Rect::from_min_max(
                pos2(grid.left(), row.top()),
                pos2(grid.right(), row.bottom()),
            );
            if track_grid.intersects(grid) {
                let id = Id::unique(("track_lane", channel));
                let resp =
                    body_ui.interact(track_grid.intersect(grid), id, Sense::click_and_drag());
                grid_painter.hline(
                    grid.x_range(),
                    row.bottom(),
                    Stroke::new(1.0_f32, SOFT_LINE),
                );
                if resp.clicked() {
                    self.piano_focus = false;
                    self.select(channel.clone(), None);
                    if !self.draw_tool
                        && let Some(pointer) = resp.interact_pointer_pos()
                    {
                        self.locate(self.beat(chart.beat(pointer.x)).max(0.));
                    }
                }
                if resp.drag_started()
                    && self.arrange_gesture.is_none()
                    && !self.draw_tool
                    && !self.hand_pan
                {
                    self.piano_focus = false;
                    self.timeline_box = ui.input(|i| i.pointer.press_origin());
                }
                if let Some(track) = channel.track(&doc.project) {
                    let clicked_beat = resp
                        .interact_pointer_pos()
                        .map_or(self.position.beat, |p| chart.beat(p.x));
                    if resp.double_clicked() || (resp.clicked() && self.draw_tool) {
                        self.new_note_clip(doc, channel, self.beat(clicked_beat).max(0.));
                    }
                    resp.context_menu(|ui| {
                        if ui.keycap("Nieuwe notenclip hier").clicked() {
                            self.new_note_clip(
                                doc,
                                channel,
                                self.beat(chart.beat(
                                    ui.ctx().pointer_latest_pos().map_or(grid.left(), |p| p.x),
                                ))
                                .max(0.),
                            );
                            ui.close();
                        }
                    });
                    let name = channel.name();
                    for (index, clip) in track.clips.iter().enumerate() {
                        let (start, length) = clip_range(clip);
                        let active = self
                            .clips_selected
                            .iter()
                            .any(|(track, clip)| track == name && *clip == index)
                            || (self.track.as_ref() == Some(channel) && self.clip == Some(index));
                        let drag = self.arrange_gesture.as_ref().filter(|g| matches!(&g.kind, DragKind::Clip(track, i) if track == name && *i == index));
                        let (start, end) = if let (Some(_), Some((a, b, _))) = (drag, target) {
                            (a, b)
                        } else if let (Some(gesture), Some((a, _, _))) =
                            (&self.arrange_gesture, target)
                            && matches!(gesture.kind, DragKind::Clip(..))
                            && matches!(gesture.edge, Edge::Move)
                            && active
                        {
                            let moved = start + a - gesture.start;
                            (moved, moved + length)
                        } else {
                            (start, start + length)
                        };
                        let new_row = if drag.is_some() {
                            target
                                .and_then(|(_, _, index)| index)
                                .and_then(|i| rows.get(i))
                                .map(|(channel, y, _, _)| {
                                    chart.row(*y + proof_inset(channel), row_h)
                                })
                                .unwrap_or(row)
                        } else {
                            row
                        };
                        let x1 = chart.x(start);
                        let x2 = chart.x(end);
                        let stack = doc.clip_layers[name][index] as f32;
                        let bounds = Rect::from_min_max(
                            pos2(x1, new_row.top() + 4. + stack * 12.),
                            pos2(x2.max(x1 + 6.), new_row.top() + row_h - 4. + stack * 12.),
                        );
                        if !bounds.intersects(grid) && drag.is_none() {
                            continue;
                        }
                        if self.timeline_box.is_some() {
                            clip_hits.push((name.to_owned(), index, bounds.intersect(grid)));
                        }
                        self.clip_widget(
                            &mut body_ui,
                            doc,
                            &chart,
                            grid,
                            channel,
                            index,
                            clip,
                            bounds,
                            active,
                        );
                    }
                    let live_clip = self
                        .take
                        .as_ref()
                        .filter(|take| take.channel == name && take.count.is_none())
                        .map(|take| (take.start, self.position.beat.max(take.start)))
                        .or_else(|| {
                            self.audio_progress
                                .as_ref()
                                .filter(|(track, _, _)| track == name)
                                .map(|(_, start, duration)| (*start, *start + *duration))
                        });
                    if let Some((start, end)) = live_clip {
                        let rect = Rect::from_min_max(
                            pos2(chart.x(start), row.top() + 4.),
                            pos2(chart.x(end).max(chart.x(start) + 6.), row.bottom() - 4.),
                        )
                        .intersect(grid);
                        if rect.is_positive() {
                            grid_painter.rect_filled(rect, 3., SAFFRON.gamma_multiply(0.38));
                            grid_painter.rect_stroke(
                                rect,
                                3.,
                                Stroke::new(1., SAFFRON),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
                if let Channel::Track(name) = channel {
                    self.library_track_drop(&resp, name);
                }
                if let Some(payload) = resp.dnd_release_payload::<SoundDrag>() {
                    let beat = ui
                        .ctx()
                        .pointer_interact_pos()
                        .map_or(self.position.beat, |p| chart.beat(p.x));
                    self.drop_sound(
                        doc,
                        &payload.0,
                        Some(channel),
                        Some(self.beat(beat).max(0.)),
                    );
                }
            }
            let paths: Vec<String> = self
                .automation
                .iter()
                .filter(|(track, _)| track == channel)
                .map(|(_, path)| path.clone())
                .collect();
            for (i, path) in paths.into_iter().enumerate() {
                let top = *y + *height + i as f32 * LANE;
                self.automation_lane(&mut body_ui, doc, channel, &path, &chart, grid, top);
            }
        }
        if let Some(change) = &self.pending_change
            && self.live_agent_draft.is_none()
        {
            let diff = &change.diff;
            let painter = ui.painter_at(grid);
            for (channel, y, _, height) in &rows {
                if proof_inset(channel) == 0. {
                    continue;
                }
                let row = chart.row(*y, *height);
                let strip = Rect::from_min_size(
                    pos2(grid.left() + 2., row.top()),
                    vec2(grid.width() - 4., 14.),
                );
                if strip.intersects(grid) {
                    painter.rect_filled(strip, 2., OBSIDIAN.gamma_multiply(0.92));
                    theme::paint_preview_strip(&painter, strip);
                    painter.text(
                        strip.left_center() + vec2(8., 0.),
                        Align2::LEFT_CENTER,
                        "PROEF",
                        FontId::proportional(9.),
                        GOLD,
                    );
                }
            }
            if !diff.tracks_added.is_empty() || proof_targets.is_empty() {
                let label = if diff.tracks_added.is_empty() {
                    "PROEF".into()
                } else {
                    format!("PROEF · {}", diff.tracks_added.join(", "))
                };
                let text = p.layout_no_wrap(label, FontId::proportional(10.), GOLD);
                let width = (text.size().x + 16.).min((grid.width() - 8.).max(16.));
                let strip = Rect::from_min_size(
                    pos2(grid.right() - width - 4., grid.top() - 17.),
                    vec2(width, 15.),
                );
                let painter = ui.painter_at(strip);
                painter.rect_filled(strip, 2., OBSIDIAN);
                theme::paint_preview_strip(&painter, strip);
                painter.galley(strip.left_top() + vec2(8., 1.), text, GOLD);
            }
        }
        self.drop_zone = Some(DropZone {
            rows: drop_rows
                .into_iter()
                .map(|(rect, name)| {
                    (
                        Rect::from_min_max(
                            pos2(grid.left(), rect.top()),
                            pos2(grid.right(), rect.bottom()),
                        ),
                        name,
                    )
                })
                .collect(),
            x0: chart.x0,
            zoom: chart.beats,
        });
        self.track_reorder(ui, doc, &chart, &rows, body);
        if let Some(origin) = self.timeline_box
            && let Some(pointer) = ui.ctx().pointer_latest_pos()
        {
            let selection = Rect::from_two_pos(origin, pointer).intersect(grid);
            grid_painter.rect_filled(selection, 0., SAFFRON.gamma_multiply(0.18));
            grid_painter.rect_stroke(selection, 0., Stroke::new(1., SAFFRON), StrokeKind::Inside);
            if ui.input(|i| i.pointer.primary_released()) {
                let found: BTreeSet<_> = clip_hits
                    .into_iter()
                    .filter(|(_, _, rect)| rect.is_positive() && selection.intersects(*rect))
                    .map(|(name, index, _)| (name, index))
                    .collect();
                if let Some((name, index)) = found.first() {
                    self.select(Channel::Track(name.clone()), Some(*index));
                }
                self.clips_selected = found;
                self.timeline_box = None;
            }
        }
        let content_end =
            (body.top() + total - self.timeline_scroll.y).clamp(body.top(), body.bottom());
        let empty = Rect::from_min_max(pos2(grid.left(), content_end), grid.max);
        if empty.is_positive() {
            let resp = body_ui.interact(
                empty,
                Id::unique("empty_arrangement"),
                Sense::click_and_drag(),
            );
            if resp.clicked()
                && !self.hand_pan
                && let Some(pointer) = resp.interact_pointer_pos()
            {
                self.piano_focus = false;
                self.locate(self.beat(chart.beat(pointer.x)).max(0.));
            }
            if resp.drag_started()
                && self.arrange_gesture.is_none()
                && !self.draw_tool
                && !self.hand_pan
            {
                self.piano_focus = false;
                self.timeline_box = ui.input(|i| i.pointer.press_origin());
            }
            if let Some(payload) = resp.dnd_release_payload::<crate::library_ui::LibraryDrag>() {
                self.drop_library_entry(&payload.0, None);
            }
            if let Some(payload) = resp.dnd_release_payload::<SoundDrag>() {
                let at = ui
                    .ctx()
                    .pointer_interact_pos()
                    .map_or(self.position.beat, |p| chart.beat(p.x));
                self.drop_sound(doc, &payload.0, None, Some(self.beat(at).max(0.)));
            }
        }
        if grid.x_range().contains(chart.x(self.position.beat)) {
            let x = chart.x(self.position.beat);
            p.vline(
                x,
                (area.top() + section_h)..=body.bottom(),
                Stroke::new(1.35_f32, SAFFRON),
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(x - 4., area.top() + section_h),
                    pos2(x + 4., area.top() + section_h),
                    pos2(x, area.top() + section_h + 7.),
                ],
                SAFFRON,
                Stroke::NONE,
            ));
        }
        if let (Some(gesture), Some((start, end, destination))) =
            (self.arrange_gesture.clone(), target)
        {
            if ui.input(|i| i.pointer.primary_released()) {
                self.arrange_gesture = None;
                self.finish_arrange(doc, &rows, gesture, start, end, destination);
            } else if let DragKind::Clip(name, index) = &gesture.kind
                && matches!(gesture.edge, Edge::Move)
                && self.preview_due()
                && ui.input(|i| i.pointer.delta() != Vec2::ZERO)
            {
                let mut project = doc.project.clone();
                self.move_selection(
                    doc,
                    &mut project,
                    name,
                    *index,
                    destination.and_then(|i| rows.get(i).map(|r| &r.0)),
                    start,
                );
                self.preview(doc, || project);
            }
        } else if ui.input(|i| i.pointer.primary_released()) {
            self.arrange_gesture = None;
        }

        let hbar = Rect::from_min_max(
            pos2(grid.left() + 2., body.bottom() + 4.),
            pos2(grid.right() - 2., area.bottom() - 4.),
        );
        if let Some(v) = scrollbar(
            ui,
            hbar,
            "timeline_h",
            self.timeline_scroll.x,
            max_x,
            grid.width(),
            true,
        ) {
            self.follow_suspended |= self.timeline_scroll.x != v;
            self.timeline_scroll.x = v;
        }
        let vbar = Rect::from_min_max(
            pos2(grid.right() + 2., body.top()),
            pos2(area.right() - 2., body.bottom()),
        );
        if let Some(v) = scrollbar(
            ui,
            vbar,
            "timeline_v",
            self.timeline_scroll.y,
            max_y,
            body.height(),
            false,
        ) {
            self.follow_suspended |= self.timeline_scroll.y != v;
            self.timeline_scroll.y = v;
        }

        ui.allocate_rect(full, Sense::hover());
    }

    pub fn arrangement_keys(&mut self, ctx: &Context, doc: &Arc<Document>) {
        if self.arrange_gesture.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
            && let Some(Channel::Track(name)) = &self.track
            && let Some(track) = doc.project.tracks.get(name)
            && !track.clips.is_empty()
        {
            self.clips_selected = (0..track.clips.len())
                .map(|index| (name.clone(), index))
                .collect();
            self.clip = Some(0);
            ctx.request_repaint();
            return;
        }
        let operation = ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Delete)
                || i.consume_key(Modifiers::NONE, Key::Backspace)
            {
                Some(ClipAction::Delete)
            } else if i.consume_key(Modifiers::COMMAND, Key::D) {
                Some(ClipAction::Duplicate)
            } else if i.consume_key(Modifiers::NONE, Key::S)
                || i.consume_key(Modifiers::COMMAND, Key::E)
            {
                Some(ClipAction::Split)
            } else {
                None
            }
        });
        if let (Some(operation), Some(Channel::Track(name)), Some(index)) =
            (operation, &self.track, self.clip)
        {
            let name = name.clone();
            if self.clips_selected.len() > 1 {
                self.edit_clip_group(doc, operation);
            } else {
                self.clip_action(doc, &name, index, operation);
            }
        }
    }

    fn edit_clip_group(&mut self, doc: &Arc<Document>, action: ClipAction) {
        let mut project = doc.project.clone();
        let chosen: Vec<_> = self
            .clips_selected
            .iter()
            .filter_map(|(name, i)| {
                let clip = doc.project.tracks.get(name)?.clips.get(*i)?;
                Some((name, *i, clip, clip_range(clip)))
            })
            .collect();
        let start = chosen
            .iter()
            .map(|(_, _, _, (start, _))| *start)
            .fold(f64::INFINITY, f64::min);
        let end = chosen
            .iter()
            .map(|(_, _, _, (start, len))| start + len)
            .fold(0., f64::max);
        let distance = end - start;
        let mut next = BTreeSet::new();
        let mut copied: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for (name, index, clip, (start, length)) in chosen.into_iter().rev() {
            let clips = &mut project.tracks.get_mut(name).unwrap().clips;
            match action {
                ClipAction::Delete => {
                    clips.remove(index);
                }
                ClipAction::Duplicate => {
                    let mut clip = clip.clone();
                    set_start(&mut clip, start + distance);
                    next.insert((name.clone(), clips.len()));
                    clips.push(clip);
                    copied.entry(name).or_default().push(start..start + length);
                }
                ClipAction::Split if start < self.cue && self.cue < start + length => {
                    let seconds = sample_seconds(doc, clip);
                    clips[index] = trim_clip(clip, start, self.cue, &doc.project, seconds);
                    next.insert((name.clone(), clips.len()));
                    clips.push(trim_clip(
                        clip,
                        self.cue,
                        start + length,
                        &doc.project,
                        seconds,
                    ));
                }
                ClipAction::Split => {
                    next.insert((name.clone(), index));
                }
            }
        }
        for (track, ranges) in copied {
            shift_automation(&mut project, track, track, &ranges, end - start, true);
        }
        if let Some((track, index)) = next.first() {
            self.select(Channel::Track(track.clone()), Some(*index));
        } else {
            self.clip = None;
        }
        self.clips_selected = next;
        self.edit(doc, project);
    }

    /// Seconds between ruler marks in Free mode, so marks stay a comfortable distance apart.
    fn second_step(&self, tempo: f64, spacing: f32) -> f64 {
        let pixels_per_second = self.zoom as f64 * tempo / 60.;
        [0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300.]
            .into_iter()
            .find(|step| step * pixels_per_second >= f64::from(spacing))
            .unwrap_or(600.)
    }

    fn draw_time_grid(&self, p: &Painter, chart: &Chart, grid: Rect, bar: f64, tempo: f64) {
        let (first, last) = (chart.beat(grid.left()).max(0.), chart.beat(grid.right()));
        if !self.pulse {
            // Free time: faint second lines, no bars.
            let step = self.second_step(tempo, 48.) * tempo / 60.;
            let mut beat = (first / step).floor() * step;
            while beat <= last {
                p.vline(
                    chart.x(beat),
                    grid.y_range(),
                    Stroke::new(1.0_f32, SOFT_LINE),
                );
                beat += step;
            }
            return;
        }
        let minor = if self.zoom >= 92. {
            0.25
        } else if self.zoom >= 26. {
            1.
        } else {
            4.
        };
        let mut beat = (first / minor).floor() * minor;
        while beat <= last {
            let x = chart.x(beat);
            p.vline(x, grid.y_range(), Stroke::new(1.0_f32, SOFT_LINE));
            beat += minor;
        }
        let step = (4. / (bar as f32 * self.zoom)).ceil().max(1.) as f64;
        let step = step * bar;
        let mut beat = (first / step).floor() * step;
        while beat <= last {
            p.vline(chart.x(beat), grid.y_range(), Stroke::new(1.0_f32, LINE));
            beat += step;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ruler(
        &mut self,
        ui: &mut Ui,
        chart: &Chart,
        grid: Rect,
        bar: f64,
        tempo: f64,
        ghost: Option<(f64, f64, Option<usize>)>,
        section_h: f32,
    ) {
        let rect = Rect::from_min_max(
            pos2(grid.left(), chart.area.top() + section_h),
            pos2(grid.right(), chart.area.top() + section_h + RULER),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0., PANEL);
        let drag = self
            .arrange_gesture
            .as_ref()
            .is_some_and(|g| matches!(g.kind, DragKind::Loop));
        if self.looping || drag {
            let (start, end) = if drag {
                ghost.map_or((self.loop_range.start, self.loop_range.end), |(a, b, _)| {
                    (a, b)
                })
            } else {
                (self.loop_range.start, self.loop_range.end)
            };
            let r = Rect::from_min_max(
                pos2(chart.x(start), rect.top() + 3.),
                pos2(chart.x(end), rect.bottom() - 3.),
            );
            p.rect_filled(r, 2., Color32::from_rgb(77, 61, 40));
            p.hline(r.x_range(), r.top(), Stroke::new(1.5_f32, SAFFRON));
            p.vline(r.left(), r.y_range(), Stroke::new(1.0_f32, SAFFRON));
            p.vline(r.right(), r.y_range(), Stroke::new(1.0_f32, SAFFRON));
        }
        let (mark, unit, text): (f64, f64, fn(f64) -> String) = if self.pulse {
            let step = (26. / (bar as f32 * self.zoom)).ceil().max(1.) as f64;
            (step * bar, bar, |i| format!("{}", i as u64 + 1))
        } else {
            let seconds = self.second_step(tempo, 48.);
            (seconds * tempo / 60., tempo / 60., seconds_label)
        };
        let mut n = (chart.beat(rect.left()) / mark).floor().max(0.);
        while chart.x(n * mark) <= rect.right() {
            let beat = n * mark;
            let x = chart.x(beat);
            p.vline(
                x,
                rect.bottom() - 6. ..=rect.bottom(),
                Stroke::new(1.0_f32, MUTED),
            );
            p.text(
                pos2(x + 6., rect.center().y - 1.),
                Align2::LEFT_CENTER,
                text(if self.pulse {
                    beat / unit
                } else {
                    (beat / unit * 1000.).round() / 1000.
                }),
                FontId::proportional(12.),
                MUTED,
            );
            n += 1.;
        }
        p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, LINE));
        let response = ui
            .interact(rect, Id::unique("time_ruler"), Sense::click_and_drag())
            .on_hover_cursor(if self.ruler_zoom.is_some() {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::ZoomIn
            })
            .on_hover_text(
                "Click to seek · drag down/up to zoom, sideways to pan (Ableton style) · Shift+drag for loop",
            );
        if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            self.piano_focus = false;
            self.locate(self.beat(chart.beat(pointer.x)).max(0.));
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let shift = ui.input(|i| i.modifiers.shift);
            let near_left = self.looping && (origin.x - chart.x(self.loop_range.start)).abs() <= 8.;
            let near_right = self.looping && (origin.x - chart.x(self.loop_range.end)).abs() <= 8.;
            if shift || near_left || near_right {
                let beat = self.beat(chart.beat(origin.x)).max(0.);
                let (start, end, edge) = if near_left {
                    (self.loop_range.start, self.loop_range.end, Edge::Left)
                } else if near_right {
                    (self.loop_range.start, self.loop_range.end, Edge::Right)
                } else {
                    (beat, beat, Edge::Right)
                };
                self.arrange_gesture = Some(Gesture {
                    kind: DragKind::Loop,
                    edge,
                    origin,
                    start,
                    end,
                });
            } else {
                // Ableton Live magnifying-glass ruler drag: vertical = zoom around click,
                // horizontal = pan.
                self.ruler_zoom = Some((origin.x - grid.left()).clamp(0., grid.width()));
            }
        }
        if response.dragged()
            && let Some(pivot) = self.ruler_zoom
        {
            let delta = response.drag_delta();
            if delta.y.abs() > 0.01 {
                self.zoom_at((delta.y * 0.012).exp(), pivot);
            }
            if delta.x.abs() > 0.01 {
                self.follow_suspended = true;
                self.timeline_scroll.x = (self.timeline_scroll.x - delta.x).max(0.);
            }
        }
        if response.drag_stopped() {
            self.ruler_zoom = None;
        }
    }

    fn tracks_corner(&self, ui: &mut Ui, chart: &Chart) {
        let corner = Rect::from_min_size(chart.area.min, vec2(HEADER, RULER));
        ui.painter().hline(
            corner.x_range(),
            corner.bottom(),
            Stroke::new(1.0_f32, LINE),
        );
        ui.scope_builder(
            UiBuilder::new().max_rect(corner.shrink2(vec2(12., 4.))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(label("SPOREN"));
                });
            },
        );
    }

    fn sections(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        grid: Rect,
        ghost: Option<(f64, f64, Option<usize>)>,
    ) {
        let band = Rect::from_min_size(
            pos2(grid.left(), chart.area.top()),
            vec2(grid.width(), SECTION),
        );
        let label_rect = Rect::from_min_size(chart.area.min, vec2(HEADER, SECTION + RULER));
        ui.painter().hline(
            label_rect.x_range(),
            label_rect.bottom(),
            Stroke::new(1.0_f32, LINE),
        );
        ui.scope_builder(
            UiBuilder::new().max_rect(label_rect.shrink2(vec2(12., 4.))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(label("SECTIES"));
                    if ui
                        .small_keycap("+")
                        .on_hover_text("Voeg op deze plek een benoemd deel toe")
                        .clicked()
                    {
                        self.add_section(doc, self.position.beat);
                    }
                });
                ui.label(label("SPOREN"));
            },
        );
        let response = ui.interact(band, Id::unique("sections_band"), Sense::click());
        if response.double_clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.add_section(doc, chart.beat(p.x).max(0.));
        }
        let painter = ui.painter_at(band);
        painter.rect_filled(band, 0., DARK);
        painter.hline(band.x_range(), band.bottom(), Stroke::new(1.0_f32, LINE));
        let mut sections: Vec<_> = doc.project.sections.iter().collect();
        sections.sort_by(|(a, section_a), (b, section_b)| {
            section_a
                .start_beats
                .total_cmp(&section_b.start_beats)
                .then_with(|| a.cmp(b))
        });
        for (name, section) in sections {
            let dragging = self
                .arrange_gesture
                .as_ref()
                .is_some_and(|g| matches!(&g.kind, DragKind::Section(n) if n == name));
            let (start, end) = if dragging {
                ghost.map_or(
                    (
                        section.start_beats,
                        section.start_beats + section.length_beats,
                    ),
                    |(a, b, _)| (a, b),
                )
            } else {
                (
                    section.start_beats,
                    section.start_beats + section.length_beats,
                )
            };
            let rect = Rect::from_min_max(
                pos2(chart.x(start) + 1., band.top() + 3.),
                pos2(chart.x(end) - 1., band.bottom() - 3.),
            );
            if !rect.is_positive() || !rect.intersects(band) {
                continue;
            }
            let selected = self.section.as_ref() == Some(name);
            painter.rect_filled(
                rect,
                4.,
                if selected {
                    Color32::from_rgb(84, 65, 43)
                } else {
                    RAISED
                },
            );
            painter.rect_stroke(
                rect,
                4.,
                Stroke::new(1.0_f32, if selected { SAFFRON } else { LINE }),
                StrokeKind::Inside,
            );
            let pointer = ui.ctx().pointer_hover_pos();
            let edge = pointer.map_or(Edge::Move, |p| hit_edge(rect, p));
            let r = ui
                .interact(
                    rect.intersect(band),
                    Id::unique(("section", name)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(edge_cursor(edge));

            let clipped = painter.with_clip_rect(rect.intersect(band).shrink2(vec2(5., 0.)));
            let text = section
                .key
                .as_ref()
                .map_or_else(|| name.clone(), |key| format!("{name}    /    {key}"));
            clipped.text(
                pos2(rect.left().max(band.left()) + 8., rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.),
                if selected { GOLD } else { MUTED },
            );
            if r.clicked() || r.secondary_clicked() || r.drag_started() {
                self.section = Some(name.clone());
            }
            if r.drag_started()
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            {
                self.arrange_gesture = Some(Gesture {
                    kind: DragKind::Section(name.clone()),
                    edge: hit_edge(rect, origin),
                    origin,
                    start,
                    end,
                });
            }
            let key = section.key.as_deref().unwrap_or("");
            egui::Popup::context_menu(&r)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.label(label("NAAM VAN SECTIE"));
                    if let Some(next) =
                        text_field(ui, Id::unique(("section_name", name)), name, 120., "Naam")
                    {
                        self.update_section(doc, name, &next, section.clone());
                        ui.close();
                    }
                    ui.label(label("TOONSOORT"));
                    if let Some(next) = text_field(
                        ui,
                        Id::unique(("section_key", name)),
                        key,
                        120.,
                        &doc.project.key,
                    ) {
                        let mut s = section.clone();
                        s.key = (!next.trim().is_empty()).then(|| next.trim().into());
                        self.update_section(doc, name, name, s);
                        ui.close();
                    }
                    if ui.keycap("Verwijder sectie").clicked() {
                        let mut project = doc.project.clone();
                        project.sections.remove(name);
                        self.edit(doc, project);
                        ui.close();
                    }
                });
        }
    }

    fn add_section(&mut self, doc: &Arc<Document>, beat: f64) {
        let mut project = doc.project.clone();
        let name = unique("section", |n| project.sections.contains_key(n));
        let bar = bar_beats(&project);
        project.sections.insert(
            name.clone(),
            Section {
                start_beats: (beat / bar).floor() * bar,
                length_beats: bar,
                key: None,
            },
        );
        self.section = Some(name);
        self.edit(doc, project);
    }
    fn update_section(&mut self, doc: &Arc<Document>, original: &str, new: &str, value: Section) {
        let new = new.trim();
        if new.is_empty() {
            self.error("Section name cannot be empty.");
            return;
        }
        let mut project = doc.project.clone();
        if original != new && project.sections.contains_key(new) {
            self.error("A section already has that name.");
            return;
        }
        project.sections.remove(original);
        project.sections.insert(new.into(), value);
        self.section = Some(new.into());
        self.edit(doc, project);
    }

    fn track_header(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        heard: Option<&Arc<Document>>,
        channel: &Channel,
        rect: Rect,
    ) {
        let color = channel_color(channel);
        let recording = self.is_recording_any();
        let renameable = *channel != Channel::Master && !recording;
        let selected = self.track.as_ref() == Some(channel);
        let p = ui.painter_at(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, 0., if selected { RAISED } else { PANEL });
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(3., rect.height() - 1.)),
            0.,
            color,
        );
        p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, LINE));
        let channel_type = match channel {
            Channel::Track(name) => display_nl::instrument_badge(&doc.project.tracks[name]),
            Channel::Return(_) => "Retour",
            Channel::Master => "Uitvoer",
        };
        let id = Id::unique(("track_header", channel));
        let response = ui.interact(rect.intersect(ui.clip_rect()), id, Sense::click_and_drag());
        if response.clicked() {
            self.piano_focus = false;
            self.select(channel.clone(), None);
        }
        if response.drag_started() && *channel != Channel::Master {
            self.track_drag = Some(channel.clone());
        }
        if response.hovered() && *channel != Channel::Master {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if response.double_clicked() && renameable {
            self.rename = Some(channel.clone());
        }
        if response.dnd_hover_payload::<SoundDrag>().is_some()
            && matches!(channel, Channel::Track(_))
        {
            p.rect_stroke(
                rect.shrink(1.),
                2.,
                Stroke::new(1.0_f32, SAFFRON),
                StrokeKind::Inside,
            );
        }
        if let Channel::Track(name) = channel {
            self.library_track_drop(&response, name);
        }
        if let Some(payload) = response.dnd_release_payload::<SoundDrag>() {
            self.drop_sound(doc, &payload.0, Some(channel), None);
        }
        let mut mix = channel.mixer(&doc.project);
        let mut next_mix = false;
        let mut preview_mix = false;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(id)
                .max_rect(rect.shrink2(vec2(9., 2.))),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(3., 0.);
                ui.spacing_mut().interact_size.y = 18.;
                ui.spacing_mut().button_padding = vec2(4., 1.);
                ui.horizontal(|ui| {
                    let name_id = id.with("rename");
                    let focus_key = name_id.with("focused");
                    if recording && self.rename.as_ref() == Some(channel) {
                        self.rename = None;
                        ui.memory_mut(|m| m.surrender_focus(name_id));
                        ui.data_mut(|d| d.remove::<bool>(focus_key));
                    }
                    if self.rename.as_ref() == Some(channel) {
                        let was_focused =
                            ui.data(|d| d.get_temp::<bool>(focus_key).unwrap_or(false));
                        if !was_focused {
                            ui.memory_mut(|m| m.request_focus(name_id));
                            ui.data_mut(|d| d.insert_temp(focus_key, true));
                        }
                        if let Some(name) =
                            text_field(ui, name_id, channel.name(), 90., "Spoornaam")
                        {
                            let trimmed = name.trim();
                            if trimmed.is_empty() {
                                self.error("Geef het spoor een naam.");
                            } else {
                                let mut project = doc.project.clone();
                                if let Some(renamed) =
                                    rename_channel(&mut project, channel, trimmed)
                                {
                                    match project.validate() {
                                        Ok(()) => {
                                            self.selection_before_rename.get_or_insert((self.track.clone(), self.clip));
                                            let clip = (self.track.as_ref() == Some(channel)).then_some(self.clip).flatten();
                                            self.edit(doc, project);
                                            self.select(renamed, clip);
                                        }
                                        Err(error) => self.error(error),
                                    }
                                } else {
                                    self.error("Er is al een spoor met die naam.");
                                }
                            }
                            self.rename = None;
                            ui.data_mut(|d| d.remove::<bool>(focus_key));
                        } else if (was_focused && !ui.memory(|m| m.has_focus(name_id)))
                            || ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter))
                        {
                            self.rename = None;
                            ui.data_mut(|d| d.remove::<bool>(focus_key));
                        }
                    } else {
                        let response = ui.add(
                            egui::Label::new(strong(display_nl::human_label(channel.name()), 14.)).truncate().sense(Sense::click()),
                        );
                        self.tutorial_track_spot(ui,channel.name(),SpotlightTarget::TrackStrip,response.rect);
                        if response.clicked() {
                            self.select(channel.clone(), None);
                        }
                        if response.double_clicked() && renameable {
                            self.rename = Some(channel.clone());
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_sized(vec2(42., 16.), egui::Label::new(RichText::new(channel_type).size(11.).color(color)).truncate());
                        if let Channel::Track(name) = channel
                            && let Some(track) = doc.project.tracks.get(name)
                            && crate::voice_mic::can_record_track(track.instrument.as_ref().map(|d| d.kind.as_str()))
                        {
                            self.voice_mic_button(
                                ui, crate::voice_mic::VoiceTarget::StudioTrack(name.clone()), "",
                                "Neem stem op", "Neem op en hoor je stem direct terug op dit spoor.",
                            );
                        }
                    });
                });
                ui.horizontal(|ui| {
                    if self.live_agent_draft.is_some() {
                        read_only_controls(ui);
                    }
                    let mute=action(ui,"M",mix.2);
                    if channel.name()=="grondtoon"{spotlight(ui,SpotlightTarget::DroneMute,mute.rect);}
                    changed_frame(ui.painter(), mute.rect, 4., self.control_lights().mixer(channel, MixerControl::Mute));
                    if mute.on_hover_text("Dempen").clicked(){
                        mix.2 = !mix.2;
                        next_mix = true;
                    }
                    if *channel != Channel::Master {
                        let solo = action(ui, "S", mix.3).on_hover_text("Solo");
                        changed_frame(ui.painter(), solo.rect, 4., self.control_lights().mixer(channel, MixerControl::Solo));
                        if solo.clicked() {
                            mix.3 = !mix.3;
                            next_mix = true;
                        }
                    }
                    if let Channel::Track(name) = channel
                        && action(ui, "R", self.armed.as_ref() == Some(name))
                            .on_hover_text("Arm this track")
                            .clicked()
                    {
                        self.armed = (self.armed.as_ref() != Some(name)).then(|| name.clone());
                    }
                    ui.add_space(2.);
                    let gain_light = self.control_lights().mixer(channel, MixerControl::Gain);
                    match mixer::inline_gain_with_light(ui, mix.0 as f32, gain_light) {
                        mixer::DragEdit::Preview(db) => {
                            mix.0 = f64::from(db);
                            preview_mix = true;
                        }
                        mixer::DragEdit::Commit(db) => {
                            mix.0 = f64::from(db);
                            next_mix = true;
                        }
                        mixer::DragEdit::None => {}
                    }
                    let pan_light = self.control_lights().mixer(channel, MixerControl::Pan);
                    if let Channel::Track(name) = channel {
                        if let Some(heard) = heard && let Some(track) = channel.track(&heard.project) {
                            let (_, rect) = ui.allocate_space(vec2(24., 24.));
                            let (response, edit) = crate::spatial_ui::puck(ui, rect, id.with("richting"), track.space, track.pan as f32);
                            let field_light = self.control_lights().level(|| GlowTarget::Field(name.clone()));
                            changed_ring(ui.painter(), rect.center(), rect.width() * 0.5 - 2., pan_light.max(field_light));
                            crate::info_view::HoverInfo::richting(&mut self.hover_info, &response, channel);
                            if response.clicked() { self.open_richting(name); }
                            if let mixer::DragEdit::Preview(pan) | mixer::DragEdit::Commit(pan) = edit {
                                let mut project = heard.project.clone();
                                project.tracks.get_mut(name).unwrap().pan = f64::from(pan);
                                self.edit_heard_project(heard, project, matches!(edit, mixer::DragEdit::Commit(_)));
                            }
                        }
                    } else {
                        match mixer::inline_pan_with_light(ui, mix.1 as f32, pan_light) {
                            mixer::DragEdit::Preview(pan) => {
                                mix.1 = f64::from(pan);
                                preview_mix = true;
                            }
                            mixer::DragEdit::Commit(pan) => {
                                mix.1 = f64::from(pan);
                                next_mix = true;
                            }
                            mixer::DragEdit::None => {}
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Channel::Track(name) = channel
                            && let Some(track) = doc.project.tracks.get(name)
                        {
                            let tide_active = doc.project.has_tide_or_warp();
                            if tide_active || track.chaos.is_some() || track.tide_follow.is_some() {
                                let eff = doc
                                    .project
                                    .track_chaos_at(track, self.position.beat)
                                    .unwrap_or(0.5);
                                let pct = (eff * 100.0).round() as u32;
                                let pill_color = if eff < 0.35 {
                                    SAFFRON
                                } else if eff > 0.65 {
                                    TIDE_ALIEN
                                } else {
                                    GOLD
                                };
                                let follow_val = track.tide_follow.unwrap_or(if tide_active { 1.0 } else { 0.0 });
                                let text = if follow_val < -0.01 {
                                    format!("↔{pct}%")
                                } else if follow_val.abs() <= 0.01 {
                                    format!("C{pct}·pin")
                                } else {
                                    format!("C{pct}%")
                                };
                                let cid = Id::unique(("track_chaos_drag", name));
                                let held = ui.data(|d| d.get_temp::<[f64; 2]>(cid));
                                let cr = ui
                                    .add(
                                        Keycap::new(
                                            RichText::new(text).size(10.).color(pill_color),
                                        )
                                        .sense(Sense::click_and_drag()),
                                    )
                                    .on_hover_cursor(CursorIcon::ResizeHorizontal)
                                    .on_hover_text(
                                        "Track Order ↔ Chaos level · drag sideways · double-click to cycle Follow / Invert (Chaos↔Order) / Pin · right-click for mode",
                                    );
                                cr.context_menu(|ui| {
                                    for (lbl, follow) in [
                                        ("Volg Stijgboog / Warp (+100%)", 1.0),
                                        ("Subtle Follow (+35%)", 0.35),
                                        ("Invert / Counter-Warp (−100% · Chaos↔Order)", -1.0),
                                        ("Subtle Counter-Warp (−50%)", -0.5),
                                        ("Pin at current Chaos (0%)", 0.0),
                                    ] {
                                        if ui.keycap(lbl).clicked() {
                                            let mut project = doc.project.clone();
                                            if let Some(t) = project.tracks.get_mut(name) {
                                                t.tide_follow = Some(follow);
                                                if t.chaos.is_none() {
                                                    t.chaos = Some((eff * 100.0).round() / 100.0);
                                                }
                                                self.edit(doc, project);
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                                if cr.double_clicked() {
                                    let mut project = doc.project.clone();
                                    if let Some(t) = project.tracks.get_mut(name) {
                                        t.tide_follow = if follow_val > 0.01 {
                                            Some(-1.0)
                                        } else if follow_val < -0.01 {
                                            Some(0.0)
                                        } else {
                                            Some(1.0)
                                        };
                                        if t.chaos.is_none() {
                                            t.chaos = Some((eff * 100.0).round() / 100.0);
                                        }
                                        self.edit(doc, project);
                                    }
                                } else if cr.dragged()
                                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                                    && let Some(ptr) = cr.interact_pointer_pos()
                                {
                                    let from = held.map_or(track.chaos.unwrap_or(eff), |[f, _]| f);
                                    let now = (from + f64::from(ptr.x - origin.x) / 140.)
                                        .clamp(0.0, 1.0);
                                    ui.data_mut(|d| d.insert_temp(cid, [from, now]));
                                    let mut project = doc.project.clone();
                                    if let Some(t) = project.tracks.get_mut(name) {
                                        t.chaos = Some((now * 100.0).round() / 100.0);
                                        if t.tide_follow.is_none() {
                                            t.tide_follow = Some(0.35);
                                        }
                                        self.preview(doc, || project);
                                    }
                                } else if cr.drag_stopped()
                                    && let Some([_, now]) = held
                                {
                                    ui.data_mut(|d| d.remove::<[f64; 2]>(cid));
                                    let mut project = doc.project.clone();
                                    if let Some(t) = project.tracks.get_mut(name) {
                                        t.chaos = Some((now * 100.0).round() / 100.0);
                                        if t.tide_follow.is_none() {
                                            t.tide_follow = Some(0.35);
                                        }
                                        self.edit(doc, project);
                                    }
                                }
                            }
                        }
                        meter(ui, self.peak(channel), vec2(ui.available_width().clamp(10., 30.), 8.));
                    });
                });
            },
        );
        if let Channel::Track(name) = channel {
            changed_frame(
                &p,
                rect,
                3.,
                self.control_lights()
                    .level(|| GlowTarget::Track(name.clone())),
            );
        }
        if next_mix || preview_mix {
            let mut project = doc.project.clone();
            channel.mix(&mut project, mix);
            if next_mix {
                self.edit(doc, project);
            } else {
                self.preview(doc, || project);
            }
        }
        response.context_menu(|ui| {
            if *channel != Channel::Master
                && ui
                    .add_enabled(renameable, Keycap::new("Hernoem spoor"))
                    .on_disabled_hover_text("Rond je opname af om het spoor te hernoemen.")
                    .clicked()
            {
                self.rename = Some(channel.clone());
                ui.data_mut(|d| d.remove::<bool>(id.with("rename").with("focused")));
                ui.close();
            }
            let returns;
            let order = match channel {
                Channel::Track(_) => doc.project.order.as_slice(),
                Channel::Return(_) => {
                    returns = doc.project.ordered_returns().cloned().collect::<Vec<_>>();
                    returns.as_slice()
                }
                Channel::Master => &[],
            };
            if let Some(i) = order.iter().position(|name| name == channel.name()) {
                for (label, target) in [
                    ("Spoor omhoog", i.checked_sub(1)),
                    ("Spoor omlaag", (i + 1 < order.len()).then_some(i + 1)),
                ] {
                    if let Some(target) = target
                        && ui.keycap(label).clicked()
                    {
                        let mut project = doc.project.clone();
                        match channel {
                            Channel::Track(_) => project.order.swap(i, target),
                            Channel::Return(_) => {
                                project.return_order = order.to_vec();
                                project.return_order.swap(i, target);
                            }
                            Channel::Master => (),
                        }
                        self.edit(doc, project);
                        ui.close();
                    }
                }
            }
            ui.keycap_menu("Automatisering", |ui| {
                let spatial = channel
                    .track(&doc.project)
                    .is_some_and(|track| track.space.is_some());
                for (path, label) in [
                    ("gain_db", "Volume"),
                    ("pan", "Pan"),
                    ("mute", "Dempen"),
                    ("solo", "Solo"),
                ]
                .into_iter()
                .filter(|(p, _)| *p != "solo" || *channel != Channel::Master)
                .filter(|(p, _)| *p != "pan" || !spatial)
                .chain(
                    Axis::ALL
                        .into_iter()
                        .filter(|_| spatial)
                        .map(|axis| (axis.path(), axis.label())),
                )
                .chain(
                    channel
                        .automation(&doc.project)
                        .keys()
                        .map(String::as_str)
                        .filter(|p| p.contains('.'))
                        .filter(|p| !spatial || Axis::for_path(p).is_none())
                        .map(|p| (p, Axis::for_path(p).map_or(p, |axis| axis.label()))),
                ) {
                    let open = self
                        .automation
                        .iter()
                        .any(|(c, p)| c == channel && p == path);
                    if ui.select_keycap(open, label).clicked() {
                        self.toggle_lane(channel.clone(), path.into());
                        ui.close();
                    }
                }
            });
            if *channel != Channel::Master
                && ui
                    .add_enabled(
                        !self.recording_channel(channel),
                        Keycap::new("Verwijder spoor"),
                    )
                    .on_disabled_hover_text("Rond je opname af om dit spoor te verwijderen.")
                    .clicked()
            {
                let mut project = doc.project.clone();
                remove_channel(&mut project, channel);
                self.edit(doc, project);
                ui.close();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_widget(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        grid: Rect,
        channel: &Channel,
        index: usize,
        clip: &Clip,
        rect: Rect,
        selected: bool,
    ) {
        let bounds = rect.intersect(grid);
        if !bounds.is_positive() {
            return;
        }
        let painter = ui.painter_at(bounds);
        let name = channel.name();
        let color = channel_color(channel);
        painter.rect_filled(
            rect,
            4.,
            color.gamma_multiply(if selected { 0.31 } else { 0.22 }),
        );
        painter.rect_stroke(
            rect,
            4.,
            Stroke::new(
                if selected { 1.5_f32 } else { 1. },
                if selected {
                    SAFFRON
                } else {
                    color.gamma_multiply(0.66)
                },
            ),
            StrokeKind::Inside,
        );
        let edge = ui
            .ctx()
            .pointer_hover_pos()
            .map_or(Edge::Move, |p| hit_edge(rect, p));
        let response = ui
            .interact(
                bounds,
                Id::unique(("clip", name, index)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(edge_cursor(edge));
        match edge {
            Edge::Repeat => {
                response.clone().on_hover_text("Drag to extend repeats");
            }
            Edge::Left | Edge::Right => {
                response
                    .clone()
                    .on_hover_text("Drag to trim · Alt moves freely");
            }
            Edge::Move => {}
        }
        self.tutorial_clip_spot(ui, name, index, response.rect);
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            self.piano_focus = false;
            let key = (name.to_owned(), index);
            let toggle = response.clicked() && ui.input(|i| i.modifiers.shift);
            let keep = response.drag_started() && self.clips_selected.contains(&key);
            let mut selection = (toggle || keep).then(|| self.clips_selected.clone());
            self.select(channel.clone(), Some(index));
            if let Some(selection) = &mut selection {
                if !toggle || !selection.remove(&key) {
                    selection.insert(key.clone());
                }
                self.clips_selected = std::mem::take(selection);
                if self.clips_selected.is_empty() {
                    self.clip = None;
                } else if !self.clips_selected.contains(&key)
                    && let Some((name, index)) = self.clips_selected.first().cloned()
                {
                    let channel = Channel::Track(name);
                    self.track = Some(channel);
                    self.clip = Some(index);
                    self.send_selected_track();
                }
            }
        }
        if response.double_clicked() && matches!(clip, Clip::Notes(_)) {
            self.editor = Editor::Notes;
            self.piano_focus = true;
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let (start, length) = clip_range(clip);
            self.arrange_gesture = Some(Gesture {
                kind: DragKind::Clip(name.into(), index),
                edge: hit_edge(rect, origin),
                origin,
                start,
                end: start + length,
            });
        }
        if let Some(payload) = response.dnd_release_payload::<SoundDrag>() {
            let beat = response
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_latest_pos())
                .map_or(self.position.beat, |p| chart.beat(p.x));
            self.drop_sound(
                doc,
                &payload.0,
                Some(channel),
                Some(self.beat(beat).max(0.)),
            );
        }
        if rect.width() >= 22. {
            let at = pos2(rect.right() - 5., rect.top() + 6.);
            painter.line_segment(
                [at - vec2(2., 0.), at + vec2(2., 0.)],
                Stroke::new(1., MUTED),
            );
            painter.line_segment(
                [at - vec2(0., 2.), at + vec2(0., 2.)],
                Stroke::new(1., MUTED),
            );
        }
        let title = match clip {
            Clip::Audio(audio) => {
                let file = &doc.project.sounds[&audio.sound].file;
                if let Some(problem) = doc.assets.media_error(&audio.sound) {
                    painter.rect_filled(rect, 4., CLIP.gamma_multiply(0.25));
                    response.clone().on_hover_text(problem);
                    format!("Missing · {file}")
                } else {
                    self.waveform(doc, audio, rect, bounds, chart.beats, &painter, color);
                    let hovered = response.contains_pointer() || self.fade_drag.is_some();
                    self.fade_handles(
                        ui,
                        doc,
                        chart,
                        name,
                        index,
                        audio,
                        rect,
                        selected || hovered,
                    );
                    if audio.gain_db == 0. {
                        audio.sound.clone()
                    } else {
                        format!("{}  {:+.1} dB", audio.sound, audio.gain_db)
                    }
                }
            }
            Clip::Notes(notes) => {
                let cached = &doc.notes[name][index];
                let period = notes.loop_beats.unwrap_or(notes.length_beats);
                let lo = cached.low;
                let hi = cached.high;
                let pitch_range = f32::from(hi.saturating_sub(lo).max(1));
                let lo_lap = (((bounds.left() - rect.left()).max(0.) / chart.beats) as f64
                    / period)
                    .floor()
                    .max(0.);
                let left = f64::from(bounds.left() - rect.left()) / f64::from(chart.beats);
                let right = f64::from(bounds.right() - rect.left()) / f64::from(chart.beats);
                let mut at = lo_lap * period;
                // Very short loop periods collapse to the primary pattern at this zoom.
                let repeats = notes.loop_beats.is_some() && period * f64::from(chart.beats) > 3.;
                while at <= right {
                    for (_, note) in cached.visible((left - at).max(0.), right - at) {
                        let x = rect.left() + ((at + note.start_beats) as f32) * chart.beats;
                        let y = rect.bottom() - 5. - f32::from(note.pitch - lo) / pitch_range * 16.;
                        let end =
                            (x + note.length_beats as f32 * chart.beats).min(rect.right() - 3.);
                        if end > x.max(bounds.left()) && x < bounds.right() {
                            painter.line_segment(
                                [pos2(x.max(rect.left() + 4.), y), pos2(end, y)],
                                Stroke::new(1.6_f32, color),
                            );
                        }
                    }
                    if !repeats {
                        break;
                    }
                    at += period;
                }
                if notes.loop_beats.is_some() {
                    format!("Frase {} · lus", index + 1)
                } else {
                    format!("Frase {}", index + 1)
                }
            }
        };
        changed_frame(
            &painter,
            rect,
            4.,
            self.control_lights()
                .level(|| GlowTarget::Clip(name.into(), index)),
        );
        if rect.width() > 44. {
            painter.text(
                pos2(bounds.left() + 8., rect.top() + 10.),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(11.),
                if selected { BONE } else { MUTED },
            );
        }
        response.context_menu(|ui| {
            if matches!(clip, Clip::Notes(_)) && ui.keycap("Open in Noten").clicked() {
                self.editor = Editor::Notes;
                ui.close();
            }
            if let Clip::Audio(audio) = clip {
                let others: Vec<String> = self
                    .clips_selected
                    .iter()
                    .filter(|(t, i)| !(t == name && *i == index))
                    .filter_map(|(t, i)| match doc.project.tracks.get(t)?.clips.get(*i)? {
                        Clip::Audio(a) => Some(a.sound.clone()),
                        _ => None,
                    })
                    .collect();
                if let [other] = others.as_slice() {
                    if ui.keycap("Meng deze twee…").clicked() {
                        self.alchemy(panels::Mode::Blend, [audio.sound.clone(), other.clone()]);
                        ui.close();
                    }
                } else if ui.keycap("Vervorm klank…").clicked() {
                    self.alchemy(
                        panels::Mode::Transform,
                        [audio.sound.clone(), String::new()],
                    );
                    ui.close();
                }
                if ui.keycap("Varianten").clicked() {
                    self.alchemy(
                        panels::Mode::Variations,
                        [audio.sound.clone(), String::new()],
                    );
                    ui.close();
                }
                if ui.keycap("Bewerk in Paint").clicked() {
                    self.paint_sound(doc, &audio.sound);
                    ui.close();
                }
                if ui.keycap("Vervorm in Kruisklank").clicked() {
                    self.assign_to_chimera(doc, doc.project.clone(), &audio.sound);
                    ui.close();
                }
                ui.separator();
            }
            for (text, action) in [
                ("Dupliceer", ClipAction::Duplicate),
                ("Splits bij afspeelkop", ClipAction::Split),
                ("Verwijder clip", ClipAction::Delete),
            ] {
                if ui.keycap(text).clicked() {
                    self.clip_action(doc, name, index, action);
                    ui.close();
                }
            }
        });
    }

    /// Fade envelopes drawn on the clip, with a handle at each end to drag the fade by hand.
    #[allow(clippy::too_many_arguments)]
    fn fade_handles(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        track: &str,
        index: usize,
        audio: &AudioClip,
        rect: Rect,
        show: bool,
    ) {
        let pixels_per_ms = chart.beats * doc.project.tempo_bpm as f32 / 60_000.;
        let length_ms = audio.length_beats * 60_000. / doc.project.tempo_bpm;
        let dragging = self
            .fade_drag
            .as_ref()
            .filter(|d| d.track == track && d.index == index);
        let pointer = ui.ctx().pointer_latest_pos();
        let live = |out: bool| -> f64 {
            match (dragging, pointer) {
                (Some(d), Some(p)) if d.out == out => {
                    let x = if out {
                        rect.right() - p.x
                    } else {
                        p.x - rect.left()
                    };
                    f64::from(x.max(0.) / pixels_per_ms).clamp(0., length_ms)
                }
                _ if out => audio.fade_out_ms,
                _ => audio.fade_in_ms,
            }
        };
        let (fade_in, fade_out) = (live(false), live(true));
        let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
        let top = rect.top() + 3.;
        let bottom = rect.bottom() - 3.;
        for (out, ms) in [(false, fade_in), (true, fade_out)] {
            if ms <= 0. {
                continue;
            }
            let width = (ms as f32 * pixels_per_ms).min(rect.width());
            let points: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.;
                    let gain = (t * std::f32::consts::FRAC_PI_2).sin();
                    let x = if out {
                        rect.right() - width * t
                    } else {
                        rect.left() + width * t
                    };
                    pos2(x, bottom - (bottom - top) * gain)
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(1.2_f32, BONE)));
        }
        if !show || rect.width() < 48. {
            return;
        }
        for (out, ms) in [(false, fade_in), (true, fade_out)] {
            let x = if out {
                (rect.right() - ms as f32 * pixels_per_ms).min(rect.right() - 16.)
            } else {
                (rect.left() + ms as f32 * pixels_per_ms).max(rect.left() + 10.)
            };
            let center = pos2(x, rect.top() + 6.);
            let handle = Rect::from_center_size(center, vec2(10., 10.));
            let id = Id::unique(("fade", track, index, out));
            let response = ui
                .interact(handle, id, Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text(format!(
                    "{} {:.0} ms · drag",
                    if out { "Fade out" } else { "Fade in" },
                    ms
                ));
            let active = response.hovered() || response.dragged();
            painter.circle_filled(center, if active { 4.5 } else { 3.5 }, GOLD);
            painter.circle_stroke(center, 4.5, Stroke::new(1.0_f32, INK));
            if response.drag_started() {
                self.fade_drag = Some(FadeDrag {
                    track: track.into(),
                    index,
                    out,
                    origin_ms: if out {
                        audio.fade_out_ms
                    } else {
                        audio.fade_in_ms
                    },
                });
            }
            let mine = self
                .fade_drag
                .as_ref()
                .is_some_and(|d| d.track == track && d.index == index && d.out == out);
            if !mine {
                continue;
            }
            let ms = (ms * 10.).round() / 10.;
            let set = |project: &mut Project| {
                if let Some(Clip::Audio(a)) = project
                    .tracks
                    .get_mut(track)
                    .and_then(|t| t.clips.get_mut(index))
                {
                    if out {
                        a.fade_out_ms = ms;
                    } else {
                        a.fade_in_ms = ms;
                    }
                }
            };
            if response.drag_stopped() {
                let origin = self.fade_drag.take().map_or(ms, |d| d.origin_ms);
                if origin != ms {
                    let mut project = doc.project.clone();
                    set(&mut project);
                    self.edit(doc, project);
                }
            } else if response.dragged() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                self.preview(doc, || {
                    let mut project = doc.project.clone();
                    set(&mut project);
                    project
                });
            }
        }
    }

    /// The selected audio clip's few qualities, and what Nada can make from it.
    fn clip_inspector(&mut self, ui: &mut Ui, doc: &Arc<Document>, chosen: &[(String, usize)]) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0., PANEL);
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0_f32, LINE));
        let sounds: Vec<String> = chosen
            .iter()
            .filter_map(|(t, i)| match doc.project.tracks.get(t)?.clips.get(*i)? {
                Clip::Audio(a) => Some(a.sound.clone()),
                _ => None,
            })
            .collect();
        ui.scope_builder(
            UiBuilder::new().max_rect(rect.shrink2(vec2(14., 6.))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    if let [(track, index)] = chosen
                        && let Some(Clip::Audio(clip)) = doc
                            .project
                            .tracks
                            .get(track)
                            .and_then(|t| t.clips.get(*index))
                    {
                        ui.label(label("CLIP"));
                        ui.label(strong(&clip.sound, 13.));
                        ui.add_space(6.);
                        let mut next = clip.clone();
                        let mut commit = false;
                        let mut preview = false;
                        let mut nudged = |nudge: Nudge, field: &mut f64| match nudge {
                            Nudge::Preview(v) => {
                                *field = v;
                                preview = true;
                            }
                            Nudge::Commit(v) => {
                                *field = v;
                                commit = true;
                            }
                            Nudge::None => {}
                        };
                        match mixer::inline_gain_drag(ui, clip.gain_db as f32) {
                            mixer::DragEdit::Preview(db) => {
                                nudged(Nudge::Preview(f64::from(db)), &mut next.gain_db)
                            }
                            mixer::DragEdit::Commit(db) => {
                                nudged(Nudge::Commit(f64::from(db)), &mut next.gain_db)
                            }
                            mixer::DragEdit::None => {}
                        }
                        let length_ms = clip.length_beats * 60_000. / doc.project.tempo_bpm;
                        ui.label(small("Fade in"));
                        nudged(
                            nudge(
                                ui,
                                ("fade_in", track, index),
                                clip.fade_in_ms,
                                0.0..=length_ms,
                                2.,
                                " ms",
                            ),
                            &mut next.fade_in_ms,
                        );
                        ui.label(small("Fade out"));
                        nudged(
                            nudge(
                                ui,
                                ("fade_out", track, index),
                                clip.fade_out_ms,
                                0.0..=length_ms,
                                2.,
                                " ms",
                            ),
                            &mut next.fade_out_ms,
                        );
                        ui.label(small("Pitch"));
                        nudged(
                            nudge(
                                ui,
                                ("pitch", track, index),
                                clip.transpose_semitones,
                                -48.0..=48.0,
                                0.01,
                                " st",
                            ),
                            &mut next.transpose_semitones,
                        );
                        for (text, value, help) in [
                            ("Reverse", &mut next.reverse, "Play the sound backwards"),
                            ("Fit tempo", &mut next.tempo_fit, "Follow the project tempo"),
                            (
                                "Loop",
                                &mut next.loop_on,
                                "Repeat the sound to fill the clip",
                            ),
                        ] {
                            if action(ui, text, *value).on_hover_text(help).clicked() {
                                *value = !*value;
                                commit = true;
                            }
                        }
                        if commit || preview {
                            let mut project = doc.project.clone();
                            project.tracks.get_mut(track).unwrap().clips[*index] =
                                Clip::Audio(next);
                            if commit {
                                self.edit(doc, project);
                            } else {
                                self.preview(doc, || project);
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let [first, ..] = sounds.as_slice()
                            && action(ui, "Varianten", false).clicked()
                        {
                            self.alchemy(panels::Mode::Variations, [first.clone(), String::new()]);
                        }
                        let (mode, text, sources) = match sounds.as_slice() {
                            [a, b] => (
                                panels::Mode::Blend,
                                "Meng deze twee…",
                                [a.clone(), b.clone()],
                            ),
                            [a] => (
                                panels::Mode::Transform,
                                "Vervorm klank…",
                                [a.clone(), String::new()],
                            ),
                            _ => return,
                        };
                        if action(ui, text, true).clicked() {
                            self.alchemy(mode, sources);
                        }
                    });
                });
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn waveform(
        &self,
        doc: &Document,
        audio: &AudioClip,
        rect: Rect,
        bounds: Rect,
        zoom: f32,
        painter: &Painter,
        color: Color32,
    ) {
        let Some(wave) = doc.assets.waveform(&audio.sound) else {
            return;
        };
        let offset = (audio.offset_s * f64::from(SAMPLE_RATE)) as usize;
        let length = wave.frames().saturating_sub(offset);
        if length == 0 {
            return;
        }
        let bpm = if audio.tempo_fit {
            doc.project.sounds[&audio.sound]
                .source_tempo_bpm
                .unwrap_or(doc.project.tempo_bpm)
        } else {
            doc.project.tempo_bpm
        };
        let frames_per_pixel = 60. * f64::from(SAMPLE_RATE) / bpm / f64::from(zoom);
        let top = rect.top() + 18.;
        let mid = top + (rect.bottom() - top - 2.) * 0.5;
        let x0 = ((bounds.left() + 2.) as i32).max(rect.left().ceil() as i32);
        let x1 = (bounds.right() - 2.) as i32;
        let draw = |x: i32, lo: usize, hi: usize| {
            if let Some(peak) = wave.peaks(lo..hi) {
                let x = x as f32;
                let min = peak.min[0].min(peak.min[1]).clamp(-1., 1.);
                let max = peak.max[0].max(peak.max[1]).clamp(-1., 1.);
                let gain = (mid - top) * 1.9;
                painter.line_segment(
                    [
                        pos2(x, (mid - max * gain).max(top)),
                        pos2(x, (mid - min * gain).min(rect.bottom() - 3.)),
                    ],
                    Stroke::new(0.9_f32, color),
                );
            }
        };
        for x in (x0..x1).step_by(2) {
            let elapsed = (f64::from(x as f32 - rect.left()).max(0.) * frames_per_pixel) as usize;
            if !audio.loop_on && elapsed >= length {
                break;
            }
            let start = elapsed % length;
            let size = (frames_per_pixel as usize * 2).max(1).min(length - start);
            let lo = if audio.reverse {
                wave.frames() - start - size
            } else {
                offset + start
            };
            draw(x, lo, lo + size);
        }
    }

    fn drag_target(
        &self,
        doc: &Document,
        chart: &Chart,
        rows: &[(Channel, f32, usize, f32)],
        drag: &Gesture,
        pointer: Pos2,
        free: bool,
    ) -> (f64, f64, Option<usize>) {
        let delta = f64::from((pointer.x - drag.origin.x) / chart.beats);
        let snap = |beat| if free { beat } else { self.beat(beat) };
        let min = if free { 0.001 } else { self.grid_min() };
        let (a, b) = if matches!(drag.kind, DragKind::Loop) && drag.start == drag.end {
            let other = snap(drag.start + delta).max(0.);
            (
                drag.start.min(other),
                drag.start.max(other).max(drag.start.min(other) + min),
            )
        } else {
            match drag.edge {
                Edge::Move => {
                    let earliest = if matches!(drag.kind, DragKind::Clip(..)) {
                        self.clips_selected
                            .iter()
                            .filter_map(|(name, i)| doc.project.tracks.get(name)?.clips.get(*i))
                            .map(|c| clip_range(c).0)
                            .fold(drag.start, f64::min)
                    } else {
                        drag.start
                    };
                    let start = snap(drag.start + delta).max(drag.start - earliest);
                    (start, start + drag.end - drag.start)
                }
                Edge::Left => (
                    snap(drag.start + delta)
                        .max(0.)
                        .min((drag.end - min).max(0.)),
                    drag.end,
                ),
                Edge::Right | Edge::Repeat => {
                    (drag.start, snap(drag.end + delta).max(drag.start + min))
                }
            }
        };
        let y = pointer.y - chart.body.top() + chart.scroll;
        let destination = if matches!(drag.kind, DragKind::Clip(..))
            && matches!(drag.edge, Edge::Move)
            && self.clips_selected.len() <= 1
        {
            rows.iter().position(|(ch, top, _, height)| {
                matches!(ch, Channel::Track(_)) && *top <= y && y < *top + *height
            })
        } else {
            None
        };
        (a, b, destination)
    }

    fn finish_arrange(
        &mut self,
        doc: &Arc<Document>,
        rows: &[(Channel, f32, usize, f32)],
        gesture: Gesture,
        start: f64,
        end: f64,
        destination: Option<usize>,
    ) {
        let mut project = doc.project.clone();
        match gesture.kind {
            DragKind::Loop => {
                self.loop_range = start..end;
                self.looping = true;
                self.set_loop();
            }
            DragKind::Section(name) => {
                if let Some(s) = project.sections.get_mut(&name) {
                    s.start_beats = start;
                    s.length_beats = end - start;
                }
                self.edit(doc, project);
            }
            DragKind::Clip(name, index) => {
                if matches!(gesture.edge, Edge::Move) {
                    if let Some((track, index)) = self.move_selection(
                        doc,
                        &mut project,
                        &name,
                        index,
                        destination.and_then(|i| rows.get(i).map(|r| &r.0)),
                        start,
                    ) && self.clips_selected.len() <= 1
                    {
                        self.select(Channel::Track(track), Some(index));
                    }
                } else if let Some(clip) = doc
                    .project
                    .tracks
                    .get(&name)
                    .and_then(|t| t.clips.get(index))
                {
                    let next = if matches!(gesture.edge, Edge::Repeat) {
                        let mut next = clip.clone();
                        match &mut next {
                            Clip::Audio(c) => {
                                c.length_beats = end - start;
                                c.loop_on = true;
                            }
                            Clip::Notes(c) => {
                                let period = c.loop_beats.unwrap_or(c.length_beats);
                                c.loop_beats = Some(period);
                                c.length_beats = (end - start).max(period);
                            }
                        }
                        next
                    } else {
                        trim_clip(clip, start, end, &doc.project, sample_seconds(doc, clip))
                    };
                    project.tracks.get_mut(&name).unwrap().clips[index] = next;
                }
                self.edit(doc, project);
            }
        }
    }

    fn move_selection(
        &self,
        doc: &Document,
        project: &mut Project,
        name: &str,
        index: usize,
        destination: Option<&Channel>,
        start: f64,
    ) -> Option<(String, usize)> {
        let (before, _) = clip_range(doc.project.tracks.get(name)?.clips.get(index)?);
        let delta = start - before;
        if self.clips_selected.len() <= 1 {
            return move_clip(project, name, index, destination, start);
        }
        let mut ranges: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for (track, index) in &self.clips_selected {
            let Some(clip) = project
                .tracks
                .get_mut(track)
                .and_then(|t| t.clips.get_mut(*index))
            else {
                continue;
            };
            let (at, length) = clip_range(clip);
            ranges.entry(track).or_default().push(at..at + length);
            set_start(clip, (at + delta).max(0.));
        }
        for (track, ranges) in ranges {
            shift_automation(project, track, track, &ranges, delta, false);
        }
        Some((name.into(), index))
    }

    pub(crate) fn new_note_clip(&mut self, doc: &Arc<Document>, channel: &Channel, beat: f64) {
        let mut project = doc.project.clone();
        let bar = bar_beats(&project);
        let Some(track) = channel.track_mut(&mut project) else {
            return;
        };
        if track.instrument.is_none() {
            self.error("Kies eerst een instrument voor dit spoor.");
            return;
        }
        let index = track.clips.len();
        track.clips.push(Clip::Notes(NoteClip {
            start_beats: beat,
            length_beats: bar,
            ..NoteClip::default()
        }));
        self.select(channel.clone(), Some(index));
        self.editor = Editor::Notes;
        self.edit(doc, project);
    }

    fn clip_action(&mut self, doc: &Arc<Document>, name: &str, i: usize, action: ClipAction) {
        let mut project = doc.project.clone();
        let Some(clip) = doc.project.tracks.get(name).and_then(|t| t.clips.get(i)) else {
            return;
        };
        let p = &doc.project;
        let (start, duration) = clip_range(clip);
        let clips = &mut project.tracks.get_mut(name).unwrap().clips;
        match action {
            ClipAction::Delete => {
                clips.remove(i);
                self.clip = None;
            }
            ClipAction::Duplicate => {
                let mut clip = clip.clone();
                set_start(&mut clip, start + duration);
                let index = clips.len();
                clips.push(clip);
                shift_automation(
                    &mut project,
                    name,
                    name,
                    &[start..start + duration],
                    duration,
                    true,
                );
                self.select(Channel::Track(name.into()), Some(index));
            }
            ClipAction::Split => {
                let beat = self.cue;
                if !(start < beat && beat < start + duration) {
                    self.error("Zet de afspeelkop binnen de clip om te splitsen.");
                    return;
                }
                let sec = sample_seconds(doc, clip);
                clips[i] = trim_clip(clip, start, beat, p, sec);
                let index = clips.len();
                clips.push(trim_clip(clip, beat, start + duration, p, sec));
                self.select(Channel::Track(name.into()), Some(index));
            }
        }
        self.edit(doc, project);
    }

    pub fn drop_sound(
        &mut self,
        doc: &Arc<Document>,
        name: &str,
        into: Option<&Channel>,
        beat: Option<f64>,
    ) {
        let Some(sound) = doc.project.sounds.get(name) else {
            return;
        };
        let mut project = doc.project.clone();
        let track = match into {
            Some(Channel::Track(name)) => name.clone(),
            Some(_) => {
                self.error("Sleep klanken naar een audio- of instrumentspoor.");
                return;
            }
            None => add_track(
                &mut project,
                name,
                beat.is_none().then(|| Device {
                    kind: "sampler".into(),
                    sound: Some(name.into()),
                    ..Device::default()
                }),
            ),
        };
        let Some(t) = project.tracks.get_mut(&track) else {
            return;
        };
        let index = if let Some(beat) = beat {
            let length = doc.assets.waveform(name).map_or(1., |w| {
                w.frames() as f64 / f64::from(SAMPLE_RATE) * project.tempo_bpm / 60.
            });
            let index = t.clips.len();
            t.clips.push(Clip::Audio(AudioClip {
                start_beats: beat,
                length_beats: length,
                sound: name.into(),
                ..AudioClip::default()
            }));
            Some(index)
        } else if let Some(device) = &mut t.instrument {
            match device.kind.as_str() {
                "sampler" | "texture" => device.sound = Some(name.into()),
                "chimera" => {
                    // The sound takes the first corner still holding an archetype.
                    use nada_core::devices::chimera::{Archetype, DEFAULT_CORNERS};
                    let mut corners: Vec<String> = (0..4)
                        .map(|i| {
                            device
                                .corners
                                .get(i)
                                .cloned()
                                .unwrap_or_else(|| DEFAULT_CORNERS[i].key().into())
                        })
                        .collect();
                    let i = corners
                        .iter()
                        .position(|c| Archetype::from_key(c).is_some())
                        .unwrap_or(0);
                    corners[i] = name.into();
                    device.corners = corners;
                }
                "drums" => {
                    let pitch = sound.root_note.unwrap_or(36).to_string();
                    device.pads.entry(pitch).or_insert_with(Pad::default).sound = name.into();
                }
                _ => {
                    t.instrument = Some(Device {
                        kind: "sampler".into(),
                        sound: Some(name.into()),
                        ..Device::default()
                    });
                    t.automation
                        .retain(|path, _| !path.starts_with("instrument."));
                }
            }
            None
        } else {
            t.instrument = Some(Device {
                kind: "sampler".into(),
                sound: Some(name.into()),
                ..Device::default()
            });
            None
        };
        self.select(Channel::Track(track), index);
        if beat.is_none() {
            self.editor = Editor::Devices;
        }
        self.edit(doc, project);
    }

    pub fn toggle_lane(&mut self, channel: Channel, path: String) {
        let target = (channel, path);
        if let Some(i) = self.automation.iter().position(|lane| *lane == target) {
            self.automation.remove(i);
        } else {
            self.automation.push(target);
        }
        self.automation_drag = None;
    }

    /// A track header dragged up or down: a line shows where it lands, release moves it.
    fn track_reorder(
        &mut self,
        ui: &Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        rows: &[(Channel, f32, usize, f32)],
        body: Rect,
    ) {
        let Some(dragged) = self.track_drag.clone() else {
            return;
        };
        let Some(pointer) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let same_kind = |c: &Channel| {
            matches!(
                (c, &dragged),
                (Channel::Track(_), Channel::Track(_)) | (Channel::Return(_), Channel::Return(_))
            )
        };
        let kin: Vec<_> = rows.iter().filter(|(c, ..)| same_kind(c)).collect();
        let y = pointer.y - chart.body.top() + chart.scroll;
        let slot = kin
            .iter()
            .position(|(_, top, lanes, height)| y < top + (height + *lanes as f32 * LANE) / 2.)
            .unwrap_or(kin.len());
        let line_y = kin.get(slot).map_or_else(
            || {
                kin.last().map_or(body.top(), |(_, top, lanes, height)| {
                    chart.body.top() + top + height + *lanes as f32 * LANE - chart.scroll
                })
            },
            |(_, top, ..)| chart.body.top() + top - chart.scroll,
        );
        if body.y_range().contains(line_y) {
            ui.painter()
                .hline(body.x_range(), line_y, Stroke::new(2.0_f32, SAFFRON));
        }
        if !ui.input(|i| i.pointer.primary_released()) {
            return;
        }
        self.track_drag = None;
        let mut order: Vec<String> = kin.iter().map(|(c, ..)| c.name().to_owned()).collect();
        let Some(from) = order.iter().position(|n| n == dragged.name()) else {
            return;
        };
        let to = if slot > from { slot - 1 } else { slot };
        if to == from {
            return;
        }
        let name = order.remove(from);
        order.insert(to, name);
        let mut project = doc.project.clone();
        match dragged {
            Channel::Track(_) => project.order = order,
            Channel::Return(_) => project.return_order = order,
            Channel::Master => return,
        }
        self.edit(doc, project);
    }

    #[allow(clippy::too_many_arguments)]
    fn automation_lane(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        path: &str,
        chart: &Chart,
        grid: Rect,
        y: f32,
    ) {
        let lane_key = (channel.clone(), path.to_owned());
        let track = channel.track(&doc.project);
        let empty = BTreeMap::new();
        let resolve = resolve_target(
            path,
            track.and_then(|t| t.instrument.as_ref()),
            channel.fx(&doc.project),
            track.map_or(&empty, |t| &t.sends),
        );
        let Ok((_, param)) = resolve else {
            self.automation.retain(|lane| *lane != lane_key);
            return;
        };
        let row = chart.row(y, LANE);
        let rect = Rect::from_min_max(
            pos2(grid.left(), row.top()),
            pos2(grid.right(), row.bottom()),
        );
        let p = ui.painter_at(rect.intersect(grid));
        let header = Rect::from_min_max(row.min, pos2(grid.left(), row.bottom()));
        let label = Axis::for_path(path).map_or(path, |axis| axis.label());
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(("lane_header", channel, path))
                .max_rect(header.shrink2(vec2(10., 8.))),
            |ui| {
                ui.horizontal(|ui| {
                    if ui.small_keycap("×").on_hover_text("Close lane").clicked() {
                        self.automation.retain(|lane| *lane != lane_key);
                    }
                    ui.add(
                        egui::Label::new(small(format!("{} · {label}", channel.name()))).truncate(),
                    );
                });
            },
        );
        p.rect_filled(rect, 0., PANEL);
        p.hline(rect.x_range(), rect.top(), Stroke::new(1.0_f32, SOFT_LINE));
        let plot = rect.shrink2(vec2(0., 8.));
        let points = channel
            .automation(&doc.project)
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let r = ui.interact(
            rect.intersect(grid),
            Id::unique(("automation", channel, path)),
            Sense::click_and_drag(),
        );
        let pointer = r
            .interact_pointer_pos()
            .or_else(|| ui.ctx().pointer_latest_pos());
        let position = |beat: f64, v: &Setting| {
            pos2(
                chart.x(beat),
                plot.bottom()
                    - plot.height() * unit(param, v.value(param).unwrap_or(param.default)) as f32,
            )
        };
        let nearest = |pos: Pos2| {
            points
                .iter()
                .position(|(beat, value)| position(*beat, value).distance(pos) < 9.)
        };
        if r.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(index) = nearest(origin)
        {
            self.automation_drag = Some(AutomationDrag {
                lane: lane_key.clone(),
                index,
                origin: points[index].clone(),
            });
        }
        // Alt lets a point go between the grid lines.
        let snap = self.snap && self.pulse && !ui.input(|i| i.modifiers.alt);
        let from_pointer = |p: Pos2| {
            let beat = chart.beat(p.x).max(0.);
            let beat = if snap {
                (beat * 4.).round() * 0.25
            } else {
                beat
            };
            let value = value_at(
                param,
                f64::from(((plot.bottom() - p.y) / plot.height()).clamp(0., 1.)),
            );
            (beat, setting(param, value))
        };
        let drag = self
            .automation_drag
            .as_ref()
            .filter(|drag| drag.lane == lane_key);
        let ghost = drag.and_then(|drag| pointer.map(|p| (drag.index, from_pointer(p))));
        let mut previous = None;
        for (i, point) in points.iter().enumerate() {
            let (beat, value) = ghost
                .as_ref()
                .filter(|(index, _)| *index == i)
                .map_or(point, |(_, p)| p);
            let xy = position(*beat, value);
            if let Some(last) = previous {
                if matches!(param.control, Control::Continuous) {
                    p.line_segment([last, xy], Stroke::new(1.2_f32, GOLD));
                } else {
                    let step = pos2(xy.x, last.y);
                    p.line_segment([last, step], Stroke::new(1.2_f32, GOLD));
                    p.line_segment([step, xy], Stroke::new(1.2_f32, GOLD));
                }
            }
            p.circle_filled(xy, 3.6, GOLD);
            previous = Some(xy);
        }
        if points.is_empty() {
            p.text(
                pos2(plot.left() + 12., plot.center().y),
                Align2::LEFT_CENTER,
                "Double-click to add a point",
                FontId::proportional(12.),
                FAINT,
            );
        }
        let tempo = doc.project.tempo_bpm;
        let pulse = self.pulse;
        let place = |beat: f64| {
            if pulse {
                format!("beat {:.2}", beat + 1.)
            } else {
                format!("{:.2} s", beat * 60. / tempo)
            }
        };
        let readout = |(beat, value): &(f64, Setting)| {
            let shown = match value {
                Setting::Number(n) => format!("{n:.2}"),
                Setting::Switch(b) => if *b { "on" } else { "off" }.to_owned(),
                Setting::Choice(c) => c.clone(),
            };
            format!("{shown} · {}", place(*beat))
        };
        // Hear the point where it is going while it moves.
        let lane_with = |point: Option<(usize, (f64, Setting))>, remove: bool| {
            let mut project = doc.project.clone();
            let lane = channel
                .automation_mut(&mut project)
                .entry(path.to_owned())
                .or_default();
            if let Some((i, (beat, value))) = point {
                if i < lane.len() {
                    lane.remove(i);
                }
                if !remove {
                    let frame_per_beat = f64::from(SAMPLE_RATE) * 60. / tempo;
                    let frame = (beat * frame_per_beat).round();
                    lane.retain(|(b, _)| (*b * frame_per_beat).round() != frame);
                    lane.push((beat, value));
                    lane.sort_by(|(a, _), (b, _)| a.total_cmp(b));
                }
            }
            if lane.is_empty() {
                channel.automation_mut(&mut project).remove(path);
            }
            project
        };
        if r.dragged()
            && let Some(ghost) = ghost.clone()
            && ui.input(|i| i.pointer.delta() != Vec2::ZERO)
        {
            self.preview(doc, || lane_with(Some(ghost), false));
        }
        let edit = if r.drag_stopped() {
            let mine = self
                .automation_drag
                .as_ref()
                .is_some_and(|drag| drag.lane == lane_key);
            let drag = if mine {
                self.automation_drag.take()
            } else {
                None
            };
            drag.and_then(|drag| {
                let still = points.get(drag.index) == Some(&drag.origin);
                pointer
                    .filter(|_| still)
                    .map(|p| lane_with(Some((drag.index, from_pointer(p))), false))
            })
        } else if r.secondary_clicked() {
            pointer
                .and_then(nearest)
                .map(|i| lane_with(Some((i, points[i].clone())), true))
        } else if r.double_clicked() {
            pointer
                .filter(|p| nearest(*p).is_none())
                .map(|p| lane_with(Some((usize::MAX, from_pointer(p))), false))
        } else {
            None
        };
        if let Some(project) = edit {
            self.edit(doc, project);
        }
        let hover = ghost
            .map(|(_, point)| point)
            .or_else(|| pointer.filter(|p| rect.contains(*p)).map(from_pointer));
        let help =
            "Double-click to add · drag to move · Alt for off-grid · right-click a point to remove";
        match hover {
            Some(point) if r.hovered() || r.dragged() => {
                r.on_hover_text(format!("{}\n{help}", readout(&point)));
            }
            _ => {
                r.on_hover_text(help);
            }
        }
    }
}

fn channel_color(channel: &Channel) -> Color32 {
    match channel {
        Channel::Track(name) => track_color(name),
        _ => FAINT,
    }
}

fn seconds_label(seconds: f64) -> String {
    if seconds >= 60. {
        format!("{}:{:02}", (seconds / 60.).floor(), (seconds % 60.).floor())
    } else if seconds.fract() == 0. {
        format!("{seconds}s")
    } else {
        format!("{seconds:.1}s")
    }
}

fn sample_seconds(doc: &Document, c: &Clip) -> Option<f64> {
    match c {
        Clip::Audio(a) => doc
            .assets
            .waveform(&a.sound)
            .map(|w| w.frames() as f64 / f64::from(SAMPLE_RATE)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum ClipAction {
    Duplicate,
    Split,
    Delete,
}

fn shift_automation(
    project: &mut Project,
    from: &str,
    to: &str,
    ranges: &[Range<f64>],
    delta: f64,
    copy: bool,
) {
    if delta == 0. && from == to {
        return;
    }
    let source = project.tracks[from].automation.clone();
    for (path, points) in source {
        let target = &project.tracks[to];
        let Ok((_, param)) =
            resolve_target(&path, target.instrument.as_ref(), &target.fx, &target.sends)
        else {
            continue;
        };
        let inside = |beat: f64| ranges.iter().any(|range| range.contains(&beat));
        let belongs = |beat, value: &Setting| inside(beat) && value.value(param).is_ok();
        let shifted: Vec<_> = points
            .iter()
            .filter(|(beat, value)| belongs(*beat, value))
            .map(|(beat, setting)| ((beat + delta).max(0.), setting.clone()))
            .collect();
        if shifted.is_empty() {
            continue;
        }
        if !copy {
            project
                .tracks
                .get_mut(from)
                .unwrap()
                .automation
                .get_mut(&path)
                .unwrap()
                .retain(|(beat, value)| !belongs(*beat, value));
        }
        let points = project
            .tracks
            .get_mut(to)
            .unwrap()
            .automation
            .entry(path)
            .or_default();
        for point in shifted {
            match points.binary_search_by(|p| p.0.total_cmp(&point.0)) {
                Ok(i) => points[i] = point,
                Err(i) => points.insert(i, point),
            }
        }
    }
}

fn move_clip(
    project: &mut Project,
    old: &str,
    index: usize,
    destination: Option<&Channel>,
    beat: f64,
) -> Option<(String, usize)> {
    let target = match destination {
        Some(Channel::Track(n)) => n.as_str(),
        _ => old,
    };
    let mut clip = project.tracks.get(old)?.clips.get(index)?.clone();
    let (start, length) = clip_range(&clip);
    set_start(&mut clip, beat);
    if target == old {
        project.tracks.get_mut(old)?.clips[index] = clip;
        shift_automation(
            project,
            old,
            target,
            &[start..start + length],
            beat - start,
            false,
        );
        return Some((old.into(), index));
    }
    project.tracks.get_mut(old)?.clips.remove(index);
    let t = project.tracks.get_mut(target)?;
    if matches!(clip, Clip::Notes(_)) && t.instrument.is_none() {
        t.instrument = Some(Device {
            kind: "synth".into(),
            ..Device::default()
        });
    }
    let index = t.clips.len();
    t.clips.push(clip);
    shift_automation(
        project,
        old,
        target,
        &[start..start + length],
        beat - start,
        false,
    );
    Some((target.into(), index))
}

fn hit_edge(rect: Rect, pos: Pos2) -> Edge {
    let limit = (rect.width() * 0.25).min(7.);
    if rect.width() >= 22. && pos.x >= rect.right() - 10. && pos.y < rect.top() + 13. {
        Edge::Repeat
    } else if pos.x <= rect.left() + limit {
        Edge::Left
    } else if pos.x >= rect.right() - limit {
        Edge::Right
    } else {
        Edge::Move
    }
}
fn edge_cursor(edge: Edge) -> CursorIcon {
    match edge {
        Edge::Move => CursorIcon::Grab,
        _ => CursorIcon::ResizeHorizontal,
    }
}

pub(crate) fn scrollbar(
    ui: &mut Ui,
    bar: Rect,
    id: &str,
    offset: f32,
    max: f32,
    view: f32,
    horizontal: bool,
) -> Option<f32> {
    if max <= 0. || !bar.is_positive() {
        return None;
    }
    let p = ui.painter();
    p.rect_filled(bar, 3., DARK);
    let length = if horizontal {
        bar.width()
    } else {
        bar.height()
    };
    let size = (view / (view + max) * length).max(22.).min(length);
    let travel = length - size;
    let shift = offset / max * travel;
    let (movement, size) = if horizontal {
        (vec2(shift, 0.), vec2(size, bar.height()))
    } else {
        (vec2(0., shift), vec2(bar.width(), size))
    };
    let thumb = Rect::from_min_size(bar.min + movement, size);
    let response = ui.interact(bar.expand(2.), Id::unique(id), Sense::click_and_drag());
    p.rect_filled(
        thumb,
        3.,
        if response.hovered() || response.dragged() {
            MUTED
        } else {
            LINE
        },
    );
    let state = response.id.with("grab");
    let axis = |p: Pos2| if horizontal { p.x } else { p.y };
    if response.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let grab = if thumb.contains(origin) {
            axis(origin) - axis(thumb.min)
        } else {
            (if horizontal { size.x } else { size.y }) / 2.
        };
        ui.data_mut(|d| d.insert_temp(state, grab));
    }
    if (response.clicked() || response.dragged())
        && travel > 0.
        && let Some(point) = response.interact_pointer_pos()
    {
        let grab = if response.clicked() {
            (if horizontal { size.x } else { size.y }) / 2.
        } else {
            ui.data(|d| d.get_temp::<f32>(state)).unwrap_or(0.)
        };
        return Some(((axis(point) - axis(bar.min) - grab) / travel * max).clamp(0., max));
    }
    None
}
