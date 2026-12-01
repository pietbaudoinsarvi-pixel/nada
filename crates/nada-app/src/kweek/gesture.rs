use super::*;
use nada_core::masters_play::{GestureStyle, apply_hold_release_gesture};

#[derive(Clone, Copy, PartialEq)]
enum Trigger {
    Pointer,
    Key,
}

struct Hold {
    trigger: Trigger,
    started: f64,
    beat: f64,
    tempo: f64,
    style: GestureStyle,
}

struct Release {
    at: f64,
    pressure: f32,
}

pub(super) struct GestureComparison {
    pub(super) heard_before: bool,
    pub(super) after: bool,
}

pub(super) struct GesturePad {
    style: GestureStyle,
    hold: Option<Hold>,
    last_frame: u64,
    released: Option<Release>,
}

impl Default for GesturePad {
    fn default() -> Self {
        Self {
            style: GestureStyle::PocketRuimte,
            hold: None,
            last_frame: 0,
            released: None,
        }
    }
}

impl GesturePad {
    pub(super) fn cancel(&mut self) {
        self.hold = None;
        self.released = None;
    }
}

fn gesture_preview_beat(project: &Project, release: f64, style: GestureStyle) -> f64 {
    let release = release.clamp(0.25, 7.5);
    let window = sketch_beats(project);
    let mut start = (release - window * 0.4).max(0.);
    // Include the band's return even when a long rest fills most of the preview.
    if style == GestureStyle::ZwareStilte
        && let Some(lane) = project.master.automation.get("mute")
        && let Some((reentry, _)) = lane.iter().find(|(beat, _)| *beat > release)
    {
        start = start.max(reentry - window * 0.75);
    }
    start
}

impl Studio {
    pub(super) fn kweek_gesture(&mut self, ui: &mut Ui) {
        let tempo = self
            .kweek_document()
            .map_or_else(|| Project::default().tempo_bpm, |doc| doc.project.tempo_bpm);
        let cue = if self.kweek.library_seed.is_some() {
            0.
        } else if self.running {
            self.position.beat
        } else {
            self.cue
        };
        let beat = self.kweek_audition_beat(tempo).unwrap_or(cue);
        let frame = ui.ctx().cumulative_frame_nr();
        let now = ui.input(|i| i.time);
        let blocked = if self.pending_change.is_some() {
            Some("Kies bij Agent Nada eerst Zet in mijn stuk of Weggooien.")
        } else if self.voice_mic.busy() || self.audio_capture.is_some() || self.take.is_some() {
            Some("Rond je opname af om het gebaar te spelen.")
        } else if self
            .kweek
            .tray
            .as_ref()
            .is_some_and(|tray| !tray.archived.iter().all(|saved| *saved))
        {
            Some(
                "Behoud je schets, laat haar los of speel verder zodra ze in Onlangs gekweekt staat.",
            )
        } else {
            None
        };
        let focused = ui.input(|i| i.focused)
            && !ui.ctx().any_popup_open()
            && !self.pending
            && blocked.is_none();
        let key_ok = focused && self.editor_keys(ui.ctx());
        let pad = &mut self.kweek.gesture;
        if frame > pad.last_frame.saturating_add(1)
            || (pad.hold.is_some() && !focused)
            || (!key_ok && pad.hold.as_ref().is_some_and(|h| h.trigger == Trigger::Key))
        {
            pad.cancel();
        }
        pad.last_frame = frame;
        let mut released = None;
        titanium_panel(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 5.);
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("Houd vast & laat los", 15.));
                ui.add_space(6.);
                for style in GestureStyle::ALL {
                    let r = ui.add_enabled(
                        pad.hold.is_none(),
                        Keycap::selectable(pad.style == style, style.label_nl())
                            .small()
                            .led(NEON),
                    );
                    if r.clicked() {
                        pad.style = style;
                    }
                    r.on_hover_text(style.help_nl());
                }
            });
            let held = pad.hold.is_some();
            let afterglow = pad.released.as_ref().map_or(0., |release| {
                release.pressure * (1. - ((now - release.at) / 0.45) as f32).clamp(0., 1.)
            });
            let flash = pad
                .released
                .as_ref()
                .is_some_and(|release| now - release.at < 0.45);
            ui.horizontal(|ui| {
                let key = Keycap::new(strong("Houd vast", 16.))
                    .min_size(vec2(149., 42.))
                    .corner_hint("H".into())
                    .keyboard(held, flash)
                    .accent(NEON)
                    .sense(Sense::click_and_drag());
                let r = ui.add_enabled(focused, key);
                let pointer_start = r.contains_pointer()
                    && ui.input(|i| {
                        i.pointer.primary_pressed()
                            && i.pointer.press_origin().is_some_and(|p| r.rect.contains(p))
                    });
                let key_start = key_ok
                    && ui.input(|i| {
                        i.modifiers.is_none()
                            && i.events.iter().any(|e| {
                                matches!(
                                    e,
                                    egui::Event::Key {
                                        key: egui::Key::H,
                                        pressed: true,
                                        repeat: false,
                                        ..
                                    }
                                )
                            })
                    });
                if pad.hold.is_none() && focused && (pointer_start || key_start) {
                    pad.released = None;
                    pad.hold = Some(Hold {
                        trigger: if pointer_start {
                            Trigger::Pointer
                        } else {
                            Trigger::Key
                        },
                        started: now,
                        beat,
                        tempo,
                        style: pad.style,
                    });
                }
                let seconds = pad.hold.as_ref().map_or(0., |h| (now - h.started).max(0.));
                let pressure = (1. - (-seconds * tempo / 120.).exp()) as f32;
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(if flash {
                            "Losgelaten · luister naar je gebaar"
                        } else {
                            blocked.unwrap_or_else(|| pad.style.help_nl())
                        })
                        .size(12.)
                        .color(if flash { NEON_BRIGHT } else { BONE }),
                    );
                    gesture_pressure_bar(ui, pressure.max(afterglow), flash);
                });
                if let Some(h) = pad.hold.as_ref() {
                    let (down, up) = ui.input(|i| match h.trigger {
                        Trigger::Key => (i.key_down(egui::Key::H), i.key_released(egui::Key::H)),
                        Trigger::Pointer => {
                            (i.pointer.primary_down(), i.pointer.primary_released())
                        }
                    });
                    if up {
                        let beats = seconds * h.tempo / 60.;
                        released = Some((beats, h.beat + beats, h.style));
                        pad.released = Some(Release {
                            at: now,
                            pressure: pressure.max(0.06),
                        });
                    }
                    if up || !down {
                        pad.hold = None;
                    }
                }
            });
            if pad.hold.is_some() || flash || released.is_some() {
                ui.ctx().request_repaint();
            }
        });
        if let Some((hold, release, style)) = released {
            let source = self.kweek_source();
            match apply_hold_release_gesture(&source, hold, release, style) {
                Ok((project, _)) => {
                    let preview_beat = gesture_preview_beat(&project, release, style);
                    self.kweek_audition_from(project.clone(), preview_beat);
                    self.stage_kweek_from(
                        source,
                        vec![Offspring {
                            label: style.label_nl(),
                            project,
                        }],
                        false,
                        preview_beat,
                    );
                    if let Some(tray) = &mut self.kweek.tray {
                        tray.gesture_comparison = Some(GestureComparison {
                            heard_before: false,
                            after: true,
                        });
                    }
                }
                Err(error) => {
                    self.kweek.gesture.released = None;
                    self.error(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library_ui::tests::{click, document, fixture_project, ui},
        test_ui::text_rect,
    };

    fn h(pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::H,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn slow_heavy_gesture_auditions_the_silence_and_the_return() {
        let source = Project {
            tempo_bpm: 10.,
            ..Default::default()
        };
        let style = GestureStyle::ZwareStilte;
        let (project, _) = apply_hold_release_gesture(&source, 4., 7., style).unwrap();
        let start = gesture_preview_beat(&project, 7., style);
        let engine = nada_core::Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let release_end = project.master.automation["mute"]
            .iter()
            .find(|(beat, _)| *beat > 7.)
            .unwrap()
            .0;
        let return_frame = engine.frames_at(release_end - start) as usize;
        let frames = creative_preview::render_sketch_from(engine, start);
        assert!(
            frames[..return_frame.saturating_sub(256)]
                .iter()
                .flatten()
                .all(|sample| sample.abs() < 0.002)
        );
        assert!(
            frames[return_frame..]
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 0.01)
        );
    }

    #[test]
    fn rhythm_pointer_release_stages_exact_gesture_and_safe_keep() {
        let mut ui = ui();
        let source = fixture_project();
        document(&mut ui, &source);
        ui.studio.switch_main_mode(crate::MainMode::Kweek);
        click(&mut ui, GestureStyle::SamTihai.label_nl(), 0. ..900.);
        let at = text_rect(&ui.draw(vec![]), "Houd vast").center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        ui.draw(vec![egui::Event::PointerMoved(at)]);
        ui.draw(vec![button(true)]);
        assert!(ui.studio.kweek.tray.is_none());
        let hold = ui.studio.kweek.gesture.hold.as_ref().unwrap();
        let (start, beat, tempo) = (hold.started, hold.beat, hold.tempo);
        for _ in 0..15 {
            ui.draw(vec![]);
        }
        ui.draw(vec![button(false)]);
        let duration =
            (ui.studio.kweek.gesture.released.as_ref().unwrap().at - start) * tempo / 60.;
        let expected =
            apply_hold_release_gesture(&source, duration, beat + duration, GestureStyle::SamTihai)
                .unwrap()
                .0;
        let tray = ui.studio.kweek.tray.as_ref().unwrap();
        assert_eq!(tray.candidate(&source).unwrap(), expected);
        assert!(ui.studio.audition.is(&AuditionOwner::Kweek));
        assert_eq!(ui.studio.kweek_source(), source);
        let mut changed = source.clone();
        changed.tempo_bpm += 1.;
        assert!(tray.candidate(&changed).is_err());
        click(&mut ui, "Behoud", 0. ..900.);
        assert_eq!(ui.studio.kweek_source(), source);
        click(&mut ui, "Voor", 0. ..900.);
        assert_eq!(ui.studio.kweek_source(), source);
        click(&mut ui, "Na", 0. ..900.);
        assert_eq!(ui.studio.kweek_source(), source);
        click(&mut ui, "Behoud", 0. ..900.);
        assert_eq!(ui.studio.kweek_source(), expected);
        let edits = ui
            .commands
            .try_iter()
            .filter(|command| matches!(command, Command::Edit(_, _)))
            .count();
        assert_eq!(edits, 1);
    }

    #[test]
    fn melody_key_release_ignores_repeat_and_respects_text_focus() {
        let mut ui = ui();
        ui.open_empty_project();
        ui.studio.switch_main_mode(crate::MainMode::Kweek);
        click(&mut ui, "Melodie", 0. ..900.);
        click(&mut ui, GestureStyle::Interlock67.label_nl(), 0. ..900.);
        ui.studio.organism_keys = true;
        ui.draw(vec![h(true, false)]);
        assert!(!ui.studio.held_keys.contains(&69));
        let started = ui.studio.kweek.gesture.hold.as_ref().unwrap().started;
        ui.draw(vec![h(true, true)]);
        assert_eq!(
            ui.studio.kweek.gesture.hold.as_ref().unwrap().started,
            started
        );
        ui.draw(vec![h(false, false)]);
        assert_eq!(
            ui.studio.kweek.tray.as_ref().unwrap().offspring[0].label,
            GestureStyle::Interlock67.label_nl()
        );
        click(&mut ui, "Laat los", 0. ..900.);
        assert!(ui.studio.kweek.tray.is_none());
        ui.studio.open_agent_nada();
        ui.draw(vec![]);
        let input = ui
            .ctx
            .read_response(Id::unique("agent_nada_input"))
            .unwrap();
        ui.click(input.rect.center());
        assert!(ui.ctx.text_edit_focused());
        ui.draw(vec![h(true, false), egui::Event::Text("h".into())]);
        assert!(ui.studio.kweek.gesture.hold.is_none());
        ui.draw(vec![h(false, false)]);
        assert!(ui.studio.kweek.tray.is_none());
    }
}
