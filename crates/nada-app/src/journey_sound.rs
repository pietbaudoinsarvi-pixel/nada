//! Human strikes and their sample-clocked receipts. File and DSP preparation stay on
//! the control side of the output stream.
use crate::{
    AudioCommand, Channel, Command, Editor, SpotlightTarget, StepGoal, StepSnapshot, Studio,
    audio::Event,
    audition::AuditionOwner,
    preferences::{FirstStrikeRecord, Preferences},
    theme::{GOLD, Keycap},
    tutorial::spotlight,
};
use eframe::egui::{Response, Ui};
use nada_core::{
    Frame, SAMPLE_RATE,
    devices::{
        self,
        sacred::{SacredEngine, SacredKind},
    },
    e8_ontology::RootId,
    live::{BowlContact, BowlEvent, Live},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct JourneySound {
    #[cfg(test)]
    test_folder: Option<PathBuf>,
    root: Option<RootId>,
    pub glass_struck: bool,
    armed: bool,
    held: Option<StepSnapshot>,
    pub closing_line: Option<&'static str>,
    first_echo: Option<Arc<[Frame]>>,
    loaded_echo: bool,
    awaiting_tap: bool,
}

pub(super) struct Performance {
    entry: StepSnapshot,
    goal: StepGoal,
    kind: SacredKind,
    params: Vec<f64>,
    track: Option<String>,
    save_to: Option<PathBuf>,
}

pub(super) enum Gesture {
    Arm(Option<Performance>),
    Press(StepSnapshot, f32),
    Shape(StepSnapshot, f64),
    Lift(StepSnapshot),
    Star(StepSnapshot, RootId, RootId, StepGoal),
    Echo(StepSnapshot, Arc<[Frame]>),
    LCut(bool),
}

#[derive(Default)]
pub(super) struct PerformanceAudio {
    arm: Option<Performance>,
    prepared: Option<Arc<[Frame]>>,
    receipt: Option<(u64, StepSnapshot, StepGoal)>,
    capture_folder: Option<PathBuf>,
    serial: u64,
    pressed: Option<(u16, u8)>,
    hit: bool,
}

const STRIKE_FILE: &str = "eerste-slag.wav";

fn strike_pcm(params: &[f64]) -> Arc<[Frame]> {
    let mut bowl = SacredEngine::new(SacredKind::Kielwater);
    bowl.note_on(48, 0., 0.9, params);
    let len = SAMPLE_RATE as usize * 4;
    (0..len)
        .map(|i| {
            if i == 480 {
                bowl.note_off(48);
            }
            let gain = ((len - 1 - i) as f32 / 1440.).min(1.);
            bowl.sample(params).map(|v| v * gain)
        })
        .collect()
}

pub(super) fn write_strike(folder: &Path, pcm: &[Frame]) -> Result<FirstStrikeRecord, String> {
    let err = |e: std::io::Error| e.to_string();
    match strike_record(folder) {
        Ok(record) => return Ok(record),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(err(e)),
    }
    std::fs::create_dir_all(folder).map_err(err)?;
    let path = folder.join(STRIKE_FILE);
    // Publish a complete WAV atomically. A second studio restores the winner's file.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let tmp = folder.join(format!(
        ".eerste-slag-{}-{}.wav",
        std::process::id(),
        now.as_nanos()
    ));
    nada_gen::Audio::from_stereo(pcm.to_vec())
        .and_then(|a| a.save_wav(&tmp))
        .map_err(|e| e.to_string())?;
    let result = std::fs::hard_link(&tmp, &path);
    let _ = std::fs::remove_file(tmp);
    if let Err(e) = result
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(err(e));
    }
    strike_record(folder).map_err(err)
}

pub(super) fn strike_record(folder: &Path) -> std::io::Result<FirstStrikeRecord> {
    let captured_at_unix = folder
        .join(STRIKE_FILE)
        .metadata()
        .and_then(|m| m.modified())?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Ok(FirstStrikeRecord {
        rel_wav_path: STRIKE_FILE.into(),
        captured_at_unix,
    })
}

fn read_strike(folder: &Path, record: &FirstStrikeRecord) -> Result<Arc<[Frame]>, String> {
    let rel = Path::new(&record.rel_wav_path);
    if rel.components().count() != 1
        || !matches!(
            rel.components().next(),
            Some(std::path::Component::Normal(_))
        )
    {
        return Err("Het pad van je eerste slag klopt niet.".into());
    }
    let audio = nada_gen::Audio::read(folder.join(rel)).map_err(|e| e.to_string())?;
    Ok(Arc::from(audio.frames()))
}

impl PerformanceAudio {
    pub fn physical(
        &mut self,
        live: &mut Live,
        track: Option<&str>,
        source: u16,
        key: u8,
        velocity: Option<f64>,
        emit: &impl Fn(Event),
    ) -> bool {
        let Some(arm) = &self.arm else { return false };
        if source == 0 || arm.track.as_deref() != track || track.is_none() {
            return false;
        }
        let entry = arm.entry;
        let result = if let Some(v) = velocity {
            if self.pressed.is_some() {
                return true;
            }
            self.pressed = Some((source, key));
            self.command(live, Gesture::Press(entry, v as f32), emit)
        } else if self.pressed == Some((source, key)) {
            self.pressed = None;
            self.command(live, Gesture::Lift(entry), emit)
        } else {
            return false;
        };
        if let Err(error) = result {
            emit(Event::Error(error));
        }
        true
    }

    pub fn cancel(&mut self) {
        self.receipt = None;
        self.pressed = None;
    }

    pub fn poll(
        &mut self,
        live: &mut Live,
        file: &std::sync::mpsc::Sender<Command>,
        emit: &impl Fn(Event),
    ) {
        if let Some(pcm) = live.take_played_journey_strike()
            && let Some(folder) = self.capture_folder.take()
        {
            if let Some(arm) = &mut self.arm {
                arm.save_to = None;
            }
            let _ = file.send(Command::SaveJourneyStrike(folder, pcm));
        }
        if let Some(tag) = live.take_journey_arrival()
            && let Some((id, entry, goal)) = self.receipt
            && id == tag
        {
            self.receipt = None;
            emit(Event::JourneyHeard(entry, goal));
        }
    }

    pub fn command(
        &mut self,
        live: &mut Live,
        gesture: Gesture,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        match gesture {
            Gesture::LCut(arrangement) => return live.journey_l_cut(arrangement),
            Gesture::Arm(arm) => {
                if self.arm.is_some() {
                    live.play_bowl(BowlEvent::Lift(BowlContact::Surface))?;
                }
                self.prepared = arm
                    .as_ref()
                    .filter(|a| matches!(a.goal, StepGoal::FirstStrike | StepGoal::FirstEcho))
                    .map(|a| strike_pcm(&a.params));
                self.arm = arm;
                self.hit = false;
                self.pressed = None;
                self.receipt = None;
                return live.journey_echo(None, 0);
            }
            _ => {}
        }
        let Some(arm) = &mut self.arm else {
            return Ok(());
        };
        let entry = arm.entry;
        let goal = arm.goal;
        self.serial = self.serial.wrapping_add(1).max(1);
        let tag = self.serial;
        match gesture {
            Gesture::Press(e, velocity) if e == entry && velocity.is_finite() => {
                let v = velocity.clamp(0.01, 1.);
                if let Some(base) = &self.prepared {
                    let pcm: Arc<[Frame]> = base.iter().map(|f| f.map(|s| s * v)).collect();
                    if goal == StepGoal::FirstEcho {
                        if self.hit {
                            return Ok(());
                        }
                        live.journey_echo(Some(pcm), tag)?;
                    } else {
                        live.journey_strike(pcm, tag, arm.save_to.is_some())?;
                        if let Some(folder) = &arm.save_to {
                            self.capture_folder.get_or_insert_with(|| folder.clone());
                        }
                    }
                    self.receipt = Some((tag, entry, goal));
                } else {
                    live.audition_bowl(arm.kind, &arm.params)?;
                    let pitch = match arm.kind {
                        SacredKind::Kantelglas => 57,
                        SacredKind::Mondzijde => 55,
                        _ => 48,
                    };
                    live.play_bowl(BowlEvent::Strike {
                        contact: BowlContact::Surface,
                        pitch,
                        cents: 0.,
                        velocity: v,
                    })?;
                    if goal == StepGoal::MouthRelease {
                        live.play_bowl(BowlEvent::OpenVowel)?;
                    }
                    if goal == StepGoal::StarGlide {
                        emit(Event::JourneyGlass(entry));
                    }
                }
                self.hit = true;
            }
            Gesture::Shape(e, value)
                if e == entry && goal == StepGoal::MouthRelease && self.hit =>
            {
                live.play_bowl(BowlEvent::Parameter { slot: 0, value })?;
            }
            Gesture::Lift(e)
                if e == entry
                    && self.hit
                    && matches!(goal, StepGoal::ReleaseC | StepGoal::MouthRelease) =>
            {
                live.play_bowl(BowlEvent::Lift(BowlContact::Surface))?;
                let wait = if goal == StepGoal::ReleaseC {
                    // lift_ms is the low partials' T60: test the sound after the fundamental has decayed.
                    let spec = devices::spec(arm.kind.id()).unwrap();
                    let lift = spec
                        .params
                        .iter()
                        .position(|p| p.name == "lift_ms")
                        .unwrap();
                    (arm.params[lift] * f64::from(SAMPLE_RATE) / 1000.) as u32
                } else {
                    SAMPLE_RATE / 25
                };
                live.play_bowl(BowlEvent::HearRelease {
                    after_frames: wait,
                    ticket: tag,
                })?;
                self.receipt = Some((tag, entry, goal));
                self.hit = false;
            }
            Gesture::Star(e, from, to, action)
                if e == entry && from != to && (goal != StepGoal::StarGlide || self.hit) =>
            {
                let retrigger = action != StepGoal::StarGlide || !self.hit;
                if retrigger {
                    live.audition_bowl(SacredKind::Kantelglas, &arm.params)?;
                }
                live.play_bowl(BowlEvent::Glide {
                    from,
                    to,
                    mirror: action == StepGoal::StarMirror,
                    retrigger,
                    pitch: 57,
                    ticket: tag,
                })?;
                self.receipt = Some((tag, entry, action));
            }
            Gesture::Echo(e, sound) if e == entry && !self.hit => {
                self.hit = true;
                live.journey_echo(Some(sound), tag)?;
                self.receipt = Some((tag, entry, StepGoal::FirstEcho));
            }
            _ => {}
        }
        Ok(())
    }
}

impl Studio {
    fn sound_gesture(&self, gesture: Gesture) {
        self.audio(AudioCommand::Journey(gesture));
    }

    pub(super) fn journey_l_cut(&self, preview_playing: bool) {
        if self.audition.is(&AuditionOwner::JourneyGround)
            || self.audition.is(&AuditionOwner::StartBed)
            || self.audition.is(&AuditionOwner::StartSketch)
        {
            self.sound_gesture(Gesture::LCut(false));
        } else if preview_playing && self.audition.is(&AuditionOwner::Journey) {
            self.sound_gesture(Gesture::LCut(true));
        }
    }

    fn journey_data_dir(&self) -> PathBuf {
        #[cfg(test)]
        if let Some(dir) = &self.journey_sound.test_folder {
            return dir.clone();
        }
        Preferences::folder()
    }

    pub(super) fn tutorial_sound_reset(&mut self) {
        #[cfg(test)]
        let folder = self.journey_sound.test_folder.take();
        if self.journey_sound.armed {
            self.sound_gesture(Gesture::Arm(None));
        }
        self.journey_sound = Default::default();
        #[cfg(test)]
        {
            self.journey_sound.test_folder = folder;
        }
    }

    pub(super) fn tutorial_sound_entry(&mut self) {
        let Some(entry) = self.tutorial_entry() else {
            return;
        };
        let Some(goal) = self.tutorial_goal() else {
            return;
        };
        self.journey_sound.held = None;
        self.journey_sound.glass_struck = false;
        if self
            .tutorial_context()
            .is_some_and(|(key, _, _)| key.slug() == "7b")
            && !self.journey_sound.loaded_echo
            && let Some(record) = &self.prefs.tutorial_first_strike
        {
            self.journey_sound.loaded_echo = true;
            match read_strike(&self.journey_data_dir(), record) {
                Ok(pcm) => self.journey_sound.first_echo = Some(pcm),
                Err(error) => self.notice(format!("Je bewaarde slag is onleesbaar · {error}")),
            }
        }
        if goal == StepGoal::FirstEcho {
            self.journey_sound.armed = false;
            self.enter_stillness();
            return;
        }
        let kind = match goal {
            StepGoal::FirstStrike => SacredKind::Kielwater,
            StepGoal::StarGlide | StepGoal::StarMirror | StepGoal::StarRing => {
                SacredKind::Kantelglas
            }
            StepGoal::MouthRelease => SacredKind::Mondzijde,
            StepGoal::ReleaseC => SacredKind::NaJeHand,
            _ => {
                if std::mem::take(&mut self.journey_sound.armed) {
                    self.sound_gesture(Gesture::Arm(None));
                }
                return;
            }
        };
        self.arm_journey_sound(entry, goal, kind);
        if goal == StepGoal::ReleaseC && self.running {
            self.set_transport(false);
        }
    }

    pub(super) fn begin_journey_echo(&mut self) {
        if self.tutorial_goal() != Some(StepGoal::FirstEcho) || self.journey_sound.armed {
            return;
        }
        let Some(entry) = self.tutorial_entry() else {
            return;
        };
        if self.running {
            self.set_transport(false);
        }
        self.monitoring = false;
        self.audio(AudioCommand::Monitor(false));
        self.arm_journey_sound(entry, StepGoal::FirstEcho, SacredKind::Kielwater);
        self.journey_sound.awaiting_tap = self.journey_sound.first_echo.is_none();
        if let Some(pcm) = self.journey_sound.first_echo.clone() {
            self.sound_gesture(Gesture::Echo(entry, pcm));
        }
    }

    pub(super) fn cancel_journey_echo(&mut self) {
        if self.tutorial_goal() == Some(StepGoal::FirstEcho) {
            self.invalidate_tutorial_echo();
            self.journey_sound.held = None;
            self.journey_sound.closing_line = None;
            self.journey_sound.awaiting_tap = false;
            self.journey_sound.armed = false;
            self.sound_gesture(Gesture::Arm(None));
        }
    }

    fn arm_journey_sound(&mut self, entry: StepSnapshot, goal: StepGoal, kind: SacredKind) {
        let instrument = self.doc.as_ref().and_then(|doc| {
            doc.project.tracks.iter().find_map(|(name, t)| {
                t.instrument
                    .as_ref()
                    .filter(|d| d.kind == kind.id())
                    .map(|d| (name.clone(), d))
            })
        });
        let track = instrument.as_ref().map(|(name, _)| name.clone());
        let params: Vec<f64> = devices::spec(kind.id())
            .unwrap()
            .params
            .iter()
            .map(|p| {
                // Octave-fixed C3 in both ends of the piece, including a moved 1A project.
                if p.name == "tuning" {
                    return 3.;
                }
                if kind == SacredKind::Mondzijde && p.name == "mouth" {
                    return 0.;
                }
                instrument
                    .as_ref()
                    .and_then(|(_, d)| d.params.get(p.name)?.value(p).ok())
                    .unwrap_or(p.default)
            })
            .collect();
        if let Some(name) = track.clone() {
            self.select(Channel::Track(name), None);
        }
        if kind == SacredKind::Kantelglas {
            if self.journey_sound.root.is_none() {
                let spec = devices::spec(kind.id()).unwrap();
                let slot = spec.params.iter().position(|p| p.name == "root").unwrap();
                self.journey_sound.root = RootId::new(params[slot] as u8);
            }
            self.editor = Editor::Devices;
        }
        let save_to = (goal == StepGoal::FirstStrike && self.prefs.tutorial_first_strike.is_none())
            .then(|| self.journey_data_dir());
        self.journey_sound.armed = true;
        self.sound_gesture(Gesture::Arm(Some(Performance {
            entry,
            goal,
            kind,
            params,
            track,
            save_to,
        })));
    }

    pub(super) fn tutorial_sound_pad(&mut self, ui: &mut Ui) {
        let Some(entry) = self.tutorial_entry() else {
            return;
        };
        let goal = self.tutorial_goal();
        let label = match goal {
            Some(StepGoal::FirstStrike) => "Sla Kielwater aan · C",
            Some(StepGoal::StarGlide) => "Sla Kantelglas aan",
            Some(StepGoal::ReleaseC) => "Houd C3 vast",
            Some(StepGoal::MouthRelease) => "Strijk van oe naar aa",
            Some(StepGoal::FirstEcho) if self.journey_sound.awaiting_tap => "Sla één keer aan",
            _ => return,
        };
        let response = ui.add(Keycap::new(label).small().accent(GOLD));
        spotlight(ui, SpotlightTarget::Strike, response.rect);
        let down = response.is_pointer_button_down_on();
        let x = || {
            response.interact_pointer_pos().map_or(0.5, |p| {
                ((p.x - response.rect.left()) / response.rect.width()).clamp(0., 1.)
            })
        };
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        let keyboard = response.clicked() && !ui.input(|i| i.pointer.any_released());
        if ((down && pressed) || keyboard || (pressed && response.clicked()))
            && self.journey_sound.held.is_none()
        {
            self.journey_sound.held = Some(entry);
            if goal == Some(StepGoal::FirstEcho) {
                self.journey_sound.awaiting_tap = false;
            }
            self.sound_gesture(Gesture::Press(entry, 0.68 + 0.32 * x()));
        }
        if down
            && ui.input(|i| i.pointer.delta().length_sq() > 0.)
            && !pressed
            && goal == Some(StepGoal::MouthRelease)
        {
            self.sound_gesture(Gesture::Shape(entry, f64::from(x().min(0.55))));
        }
        if !down && let Some(at) = self.journey_sound.held.take() {
            self.sound_gesture(Gesture::Lift(at));
        }
    }

    pub(super) fn journey_vessel_input(&mut self, ui: &Ui, hit: &Response) {
        spotlight(ui, SpotlightTarget::Strike, hit.rect);
        if hit.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_pressed())
            && let Some(entry) = self.tutorial_entry()
        {
            let position = hit.interact_pointer_pos().map_or(0.5, |p| {
                ((p.x - hit.rect.left()) / hit.rect.width()).clamp(0., 1.)
            });
            self.sound_gesture(Gesture::Press(entry, 0.62 + 0.38 * position));
        }
    }

    pub(super) fn tutorial_star_root(&self) -> RootId {
        self.journey_sound.root.unwrap_or_default()
    }

    pub(super) fn tutorial_star_move(
        &mut self,
        entry: Option<StepSnapshot>,
        to: RootId,
        action: StepGoal,
    ) {
        if let Some(entry) = entry
            && self.tutorial_entry() == Some(entry)
        {
            let from = self.tutorial_star_root();
            if from == to {
                return;
            }
            self.journey_sound.root = Some(to);
            self.sound_gesture(Gesture::Star(entry, from, to, action));
        }
    }

    pub(super) fn journey_heard(&mut self, entry: StepSnapshot, goal: StepGoal) {
        if self.tutorial_entry() != Some(entry) {
            return;
        }
        if goal == StepGoal::FirstEcho {
            if !self.stillness {
                return;
            }
            self.journey_sound.closing_line = Some(if self.journey_sound.first_echo.is_some() {
                "Dit was je eerste slag."
            } else {
                "Dit was je slag van zojuist."
            });
        }
        self.tutorial_confirm_from(Some(entry), goal);
    }

    pub(super) fn journey_strike_saved(&mut self, record: FirstStrikeRecord) {
        if self.prefs.tutorial_first_strike.is_none() {
            self.prefs.tutorial_first_strike = Some(record);
            self.send(Command::SavePreferences(self.prefs.clone()));
        }
    }
}

#[cfg(test)]
fn poll_test_playback(ui: &crate::test_ui::TestUi, audio: &mut PerformanceAudio, live: &mut Live) {
    audio.poll(live, &ui.studio.file, &|event| {
        ui.audio_events.send(event).unwrap()
    });
    let mut worker = crate::project_io::Worker::for_test(ui.studio.audio.clone());
    for command in ui.commands.try_iter() {
        if matches!(command, Command::SaveJourneyStrike(..)) {
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap();
        }
    }
}

#[cfg(test)]
pub(crate) fn first_return_fixture(
    ui: &mut crate::test_ui::TestUi,
    app_data: &Path,
    mut load: impl FnMut(&mut crate::test_ui::TestUi, nada_core::journey::JourneyKey),
    mut draw: impl FnMut(
        &mut crate::test_ui::TestUi,
        Vec<eframe::egui::Event>,
    ) -> eframe::egui::FullOutput,
) {
    use crate::test_ui::text_rect;
    use eframe::egui::{Event, Modifiers, PointerButton};
    use nada_core::{Engine, Project};
    let (mut live, mut output) =
        Live::null(Engine::prepare(&Project::default(), Path::new("."), None).unwrap());
    let mut audio = PerformanceAudio::default();
    let mut render = |ui: &mut crate::test_ui::TestUi, frames: usize| {
        let emit = |event| ui.audio_events.send(event).unwrap();
        for cmd in ui.audio.try_iter() {
            if let AudioCommand::Journey(gesture) = cmd {
                audio.command(&mut live, gesture, &emit).unwrap();
            }
        }
        let mut block = vec![[0.; 2]; frames];
        output.render(&mut block);
        poll_test_playback(ui, &mut audio, &mut live);
        block
    };
    let mut strike = |ui: &mut crate::test_ui::TestUi| {
        let frame = draw(ui, vec![]);
        let pos = text_rect(&frame, "Sla Kielwater aan · C").center();
        draw(ui, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(
                ui,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        let played = render(ui, SAMPLE_RATE as usize * 4);
        draw(ui, vec![]);
        played
    };
    ui.studio.journey_sound.test_folder = Some(app_data.to_owned());
    load(ui, "1a".parse().unwrap());
    assert!(ui.studio.prefs.tutorial_first_strike.is_none());
    let played = strike(ui);
    let first = ui.studio.prefs.tutorial_first_strike.clone().unwrap();
    let wav = read_strike(app_data, &first).unwrap();
    assert_eq!(played.len(), wav.len());
    assert!(played.iter().any(|f| f[0].abs() > 0.005));
    for (a, b) in played
        .iter()
        .skip(128)
        .take(10000)
        .zip(wav.iter().skip(128))
    {
        assert!((a[0] - 0.5 * b[0]).abs() < 0.0001);
    }
    load(ui, "1a".parse().unwrap());
    strike(ui);
    assert_eq!(ui.studio.prefs.tutorial_first_strike.as_ref(), Some(&first));
    assert_eq!(read_strike(app_data, &first).unwrap(), wav);
    load(ui, "7b".parse().unwrap());
    assert_eq!(ui.studio.journey_sound.first_echo.as_ref(), Some(&wav));
    let frame = draw(ui, vec![]);
    let pos = text_rect(&frame, "Houd C3 vast").center();
    let pointer = |pressed| eframe::egui::Event::PointerButton {
        pos,
        button: eframe::egui::PointerButton::Primary,
        pressed,
        modifiers: eframe::egui::Modifiers::NONE,
    };
    draw(ui, vec![Event::PointerMoved(pos), pointer(true)]);
    let held = render(ui, SAMPLE_RATE as usize);
    draw(ui, vec![]);
    assert!(held.iter().any(|f| f[0].abs() > 0.003));
    draw(ui, vec![pointer(false)]);
    let tail = render(ui, SAMPLE_RATE as usize / 5);
    draw(ui, vec![]);
    assert!(tail.iter().rev().take(1000).any(|f| f[0].abs() > 0.003));
    ui.studio.next_tutorial_step();
    ui.studio.next_tutorial_step();
    let mut echo = render(ui, SAMPLE_RATE as usize * 4);
    draw(ui, vec![]);
    assert!(ui.studio.journey_sound.closing_line.is_none());
    echo.extend(render(ui, SAMPLE_RATE as usize * 9));
    draw(ui, vec![]);
    // Match a stereo fingerprint of the original tap to the actual return after release.
    let fingerprint = &wav[128..384];
    assert!(echo.windows(fingerprint.len()).any(|window| {
        [0, 47, 83, 129, 197, 255]
            .into_iter()
            .all(|i| (0..2).all(|c| (window[i][c] - 0.27 * fingerprint[i][c]).abs() < 0.0004))
    }));
    assert_eq!(
        ui.studio.journey_sound.closing_line,
        Some("Dit was je eerste slag.")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_callback_played_strike_reaches_the_file_worker() {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-strike-ack",
        )
        .unwrap();
        let folder = dir.join("settings");
        let mut ui = crate::test_ui::TestUi::new();
        ui.studio.journey_sound.test_folder = Some(folder.clone());
        load(&mut ui, "1a".parse().unwrap(), &dir);
        let entry = ui.studio.tutorial_entry().unwrap();
        let (mut live, mut output) = Live::null(
            nada_core::Engine::prepare(&nada_core::Project::default(), Path::new("."), None)
                .unwrap(),
        );
        let mut audio = PerformanceAudio::default();
        let emit = |e| ui.audio_events.send(e).unwrap();
        for command in ui.audio.try_iter() {
            if let AudioCommand::Journey(gesture) = command {
                audio.command(&mut live, gesture, &emit).unwrap();
            }
        }
        let press = |audio: &mut PerformanceAudio, live: &mut Live, v| {
            audio
                .command(live, Gesture::Press(entry, v), &emit)
                .unwrap()
        };
        let mut block = [[0.; 2]; 2048];
        press(&mut audio, &mut live, 0.1);
        live.panic().unwrap();
        audio.cancel();
        output.render(&mut block);
        poll_test_playback(&ui, &mut audio, &mut live);
        assert!(block.iter().all(|frame| *frame == [0.; 2]));
        assert!(!folder.join(STRIKE_FILE).exists());

        press(&mut audio, &mut live, 0.2);
        live.audition(None).unwrap();
        output.render(&mut block);
        poll_test_playback(&ui, &mut audio, &mut live);
        assert!(!folder.join(STRIKE_FILE).exists());

        press(&mut audio, &mut live, 0.5);
        output.render(&mut block);
        assert!(block.iter().any(|frame| frame[0].abs() > 0.005));
        assert!(!folder.join(STRIKE_FILE).exists());
        press(&mut audio, &mut live, 1.);
        output.render(&mut block);
        poll_test_playback(&ui, &mut audio, &mut live);
        let record = strike_record(&folder).unwrap();
        let pcm = read_strike(&folder, &record).unwrap();
        let base = audio.prepared.as_ref().unwrap();
        assert!(
            pcm.iter()
                .zip(base.iter())
                .all(|(stored, source)| (stored[0] - source[0] * 0.5).abs() < 0.0001)
        );
        assert!(!folder.join("studio.json").exists());
        assert_eq!(
            Preferences::load_from(&folder).tutorial_first_strike,
            Some(record)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn escape_silences_a_ringing_finale_and_rejects_its_late_receipt() {
        use eframe::egui::{Event, Key, Modifiers};
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-echo-escape",
        )
        .unwrap();
        let mut ui = crate::test_ui::TestUi::new();
        load(&mut ui, "7b".parse().unwrap(), &dir);
        ui.studio.journey_sound.first_echo = Some(vec![[0.18; 2]; SAMPLE_RATE as usize].into());
        ui.studio.monitoring = true;
        ui.studio.next_tutorial_step();
        ui.studio.next_tutorial_step();
        let entry = ui.studio.tutorial_entry().unwrap();
        let (mut live, mut output) = Live::null(
            nada_core::Engine::prepare(&nada_core::Project::default(), Path::new("."), None)
                .unwrap(),
        );
        let mut mic = live.attach_monitor().unwrap();
        live.set_monitor(true);
        let mut audio = PerformanceAudio::default();
        let mut pump = |ui: &crate::test_ui::TestUi| {
            let mut stop = false;
            for command in ui.audio.try_iter() {
                match command {
                    AudioCommand::Journey(g) => audio
                        .command(&mut live, g, &|e| ui.audio_events.send(e).unwrap())
                        .unwrap(),
                    AudioCommand::Monitor(on) => live.set_monitor(on),
                    AudioCommand::Panic(_) => {
                        audio.cancel();
                        live.panic().unwrap();
                        stop = true;
                    }
                    _ => {}
                }
            }
            stop
        };
        assert!(!ui.studio.monitoring);
        assert!(!pump(&ui));
        // Feed enough mic signal to outlast the silence window. The echo still starts.
        let mut block = [[0.; 2]; 1024];
        for _ in 0..20 {
            for _ in 0..block.len() {
                mic.push([0.45; 2]).unwrap();
            }
            output.render(&mut block);
        }
        assert!(block.iter().any(|frame| (frame[0] - 0.0486).abs() < 0.0001));
        ui.draw(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!ui.studio.stillness);
        assert!(pump(&ui));
        output.render(&mut block);
        // Smooth 64-sample declick edge prevents a click on Esc, followed by complete silence.
        assert!((block[0][0] - 0.0486).abs() < 0.005);
        assert!(block[64..].iter().all(|frame| *frame == [0.; 2]));
        ui.studio.enter_stillness();
        assert_ne!(ui.studio.tutorial_entry(), Some(entry));
        ui.audio_events
            .send(crate::AudioEvent::JourneyHeard(entry, StepGoal::FirstEcho))
            .unwrap();
        ui.draw(vec![]);
        assert!(ui.studio.journey_sound.closing_line.is_none());
        assert_eq!(ui.studio.tutorial_goal(), Some(StepGoal::FirstEcho));
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn load(ui: &mut crate::test_ui::TestUi, key: nada_core::journey::JourneyKey, dir: &Path) {
        use nada_core::journey::{JourneyEdition, build_journey_key};
        let project = build_journey_key(key, JourneyEdition::Starter).unwrap();
        let text = project.to_text().unwrap();
        let path = dir.join(key.slug());
        if !path.exists() {
            nada_core::new_project_from_text(&path, &text).unwrap();
        }
        let session = nada_core::Session::open(&path).unwrap();
        let doc = Arc::new(crate::Document::new(path, text, &session));
        ui.studio.loaded(doc, true, crate::LaunchMode::Journey(key));
    }

    #[test]
    fn keyboard_and_midi_strikes_are_locked_to_c_and_stamped_before_changing_steps() {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-physical-strike",
        )
        .unwrap();
        let mut ui = crate::test_ui::TestUi::new();
        ui.studio.journey_sound.test_folder = Some(dir.join("settings"));
        let (mut live, mut out) = Live::null(
            nada_core::Engine::prepare(&nada_core::Project::default(), Path::new("."), None)
                .unwrap(),
        );
        let mut audio = PerformanceAudio::default();
        load(&mut ui, "1a".parse().unwrap(), &dir);
        let send = ui.audio_events.clone();
        let emit = |e| send.send(e).unwrap();
        for cmd in ui.audio.try_iter() {
            if let AudioCommand::Journey(g) = cmd {
                audio.command(&mut live, g, &emit).unwrap();
            }
        }
        let track = Some("kielwater");
        assert!(!audio.physical(&mut live, track, 0, 66, Some(0.8), &emit));
        assert!(!audio.physical(&mut live, Some("warme_bas"), 2, 66, Some(0.8), &emit));
        ui.draw(vec![]);
        assert!(ui.studio.prefs.tutorial_first_strike.is_none());
        let mut captures = Vec::new();
        for (port, note) in [(2, 66), (1, 41)] {
            assert!(audio.physical(&mut live, track, port, note, Some(0.8), &emit));
            let mut heard = vec![[0.; 2]; SAMPLE_RATE as usize * 4];
            out.render(&mut heard);
            poll_test_playback(&ui, &mut audio, &mut live);
            captures.push(heard);
            assert!(audio.physical(&mut live, track, port, note, None, &emit));
            ui.draw(vec![]);
        }
        assert_eq!(captures[0], captures[1]);
        let record = ui.studio.prefs.tutorial_first_strike.clone().unwrap();
        let first = read_strike(&dir.join("settings"), &record).unwrap();
        load(&mut ui, "6a".parse().unwrap(), &dir);
        let entry = ui.studio.tutorial_entry().unwrap();
        for cmd in ui.audio.try_iter() {
            if let AudioCommand::Journey(g) = cmd {
                audio.command(&mut live, g, &emit).unwrap();
            }
        }
        assert!(audio.physical(&mut live, Some("kantelglas"), 2, 69, Some(0.75), &emit));
        out.render(&mut [[0.; 2]; 1024]);
        ui.draw(vec![]);
        assert!(ui.studio.journey_sound.glass_struck);
        let from = ui.studio.tutorial_star_root();
        let to = nada_core::e8_ontology::neighbors(from)[0];
        audio
            .command(
                &mut live,
                Gesture::Star(entry, from, to, StepGoal::StarGlide),
                &emit,
            )
            .unwrap();
        out.render(&mut [[0.; 2]; 1024]);
        assert_eq!(live.take_journey_arrival(), None);
        let mut more = vec![[0.; 2]; SAMPLE_RATE as usize];
        out.render(&mut more);
        assert!(live.take_journey_arrival().is_some());
        assert_eq!(first, read_strike(&dir.join("settings"), &record).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn final_journey_without_a_saved_strike_waits_for_one_human_tap() {
        let dir =
            nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-last-tap")
                .unwrap();
        let mut ui = crate::test_ui::TestUi::new();
        ui.size = eframe::egui::vec2(1280., 760.);
        ui.studio.journey_sound.test_folder = Some(dir.join("settings"));
        load(&mut ui, "7b".parse().unwrap(), &dir);
        ui.studio.next_tutorial_step();
        ui.studio.next_tutorial_step();
        let (mut live, mut out) = Live::null(
            nada_core::Engine::prepare(&nada_core::Project::default(), Path::new("."), None)
                .unwrap(),
        );
        let mut audio = PerformanceAudio::default();
        let send = ui.audio_events.clone();
        let emit = |e| send.send(e).unwrap();
        let mut pump = |ui: &mut crate::test_ui::TestUi, frames: usize| {
            for cmd in ui.audio.try_iter() {
                if let AudioCommand::Journey(g) = cmd {
                    audio.command(&mut live, g, &emit).unwrap();
                }
            }
            let mut block = vec![[0.; 2]; frames];
            out.render(&mut block);
            poll_test_playback(ui, &mut audio, &mut live);
            ui.draw(vec![]);
            block
        };
        let quiet = pump(&mut ui, SAMPLE_RATE as usize * 4);
        assert!(quiet.iter().all(|f| *f == [0.; 2]));
        let frame = ui.draw(vec![]);
        ui.click(crate::test_ui::text_rect(&frame, "Sla één keer aan").center());
        let echo = pump(&mut ui, SAMPLE_RATE as usize * 5);
        assert!(echo.iter().any(|f| f[0].abs() > 0.005));
        assert!(ui.studio.journey_sound.closing_line.is_none());
        pump(&mut ui, SAMPLE_RATE as usize * 3);
        assert_eq!(
            ui.studio.journey_sound.closing_line,
            Some("Dit was je slag van zojuist.")
        );
        assert!(ui.studio.prefs.tutorial_first_strike.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn human_first_strike_is_write_once_and_returns_after_three_seconds_of_silence() {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-first-return",
        )
        .unwrap();
        let mut ui = crate::test_ui::TestUi::new();
        ui.size = eframe::egui::vec2(1280., 760.);
        first_return_fixture(
            &mut ui,
            &dir.join("settings"),
            |ui, key| {
                if key.slug() == "7b" {
                    std::fs::remove_dir_all(dir.join("1a")).unwrap();
                }
                load(ui, key, &dir);
            },
            crate::test_ui::TestUi::draw,
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
