//! One input take at a time, routed back to the surface that requested it.
use crate::{
    AudioCommand, Channel, Command, Document, Studio,
    audio::{NO_MIC, NO_SOUND},
    audition::AuditionOwner,
    glyphs::{self, Glyph},
    kweek::Ground,
    model,
    project_io::Capture,
};
use eframe::egui::{Key, Modifiers, Ui};
use nada_core::{
    Frame, Project, SAMPLE_RATE,
    cadence::{self, SpeechOnset},
    devices::chimera::{Archetype, DEFAULT_CORNERS},
    project::{AudioClip, Clip, Sound, TunedNote},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

pub(crate) const START_SOUND: &str = "stem-begin";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VoiceTarget {
    StartSeed,
    AgentIdea,
    GuideCrafterRhythm,
    GuideCrafterMelody,
    GuideCrafterLayer,
    KweekSpecimen(Ground),
    EarHum,
    StudioTrack(String),
    StudioDrumPad(String, u8),
    Sounds,
    SongkitsVoiceDna,
    PaintCanvas,
}

pub(crate) struct ActiveVoiceCapture {
    target: VoiceTarget,
    started_at: Instant,
}

#[derive(Clone)]
struct PendingVoice {
    target: VoiceTarget,
    project: Option<PathBuf>,
    beat: f64,
    discarded: bool,
}

#[derive(Default)]
pub(crate) struct VoiceMicState {
    active: Option<ActiveVoiceCapture>,
    pending_target: Option<PendingVoice>,
    processing: Option<VoiceJob>,
}

impl VoiceMicState {
    pub(crate) fn busy(&self) -> bool {
        self.pending_target.is_some() || self.processing.is_some()
    }
}

struct VoiceJob {
    request: PendingVoice,
    result: mpsc::Receiver<Result<PreparedVoice, String>>,
}

enum PreparedVoice {
    Start(VoiceSeed),
    AgentIdea(Arc<[Frame]>),
    Rhythm(VoicePhrase),
    Melody(VoicePhrase),
    Ear(VoicePhrase),
    Kweek(Ground, VoicePhrase, Arc<[Frame]>),
    Asset(VoiceTake),
}

impl PreparedVoice {
    fn new(request: &PendingVoice, capture: Capture) -> Result<Self, String> {
        let take = VoiceTake::trim(capture).ok_or(NO_SOUND)?;
        Ok(match request.target {
            VoiceTarget::StartSeed => Self::Start(VoiceSeed::new(take)?),
            VoiceTarget::AgentIdea => Self::AgentIdea(take.playback()?),
            VoiceTarget::GuideCrafterRhythm => Self::Rhythm(VoicePhrase {
                rhythm: VoicePhrase::analyse_rhythm(&take.playback()?),
                ..VoicePhrase::default()
            }),
            VoiceTarget::GuideCrafterMelody => Self::Melody(VoicePhrase {
                melody: cadence::analyse_melody(&take.playback()?, 60.),
                ..VoicePhrase::default()
            }),
            VoiceTarget::EarHum => Self::Ear(VoicePhrase::analyse(&take.playback()?)),
            VoiceTarget::KweekSpecimen(ground) if request.project.is_none() => {
                let frames = take.playback()?;
                Self::Kweek(ground, VoicePhrase::analyse(&frames), frames)
            }
            _ => Self::Asset(take),
        })
    }
}

#[derive(Clone)]
pub(crate) struct VoiceTake {
    pub rate: u32,
    pub channels: u16,
    pub frames: Arc<[Frame]>,
}

impl VoiceTake {
    fn trim(capture: Capture) -> Option<Self> {
        let Capture {
            rate,
            channels,
            frames,
            ..
        } = capture;
        if rate == 0 || !(1..=2).contains(&channels) {
            return None;
        }
        let window = (rate / 200).max(1) as usize;
        let energy = |block: &[Frame]| {
            (block
                .iter()
                .map(|f| f[0].powi(2).max(f[1].powi(2)))
                .sum::<f32>()
                / block.len() as f32)
                .sqrt()
        };
        let levels: Vec<_> = frames.chunks(window).map(energy).collect();
        let peak = levels.iter().copied().reduce(f32::max)?;
        // Compare against a low percentile of the take as well as the digital noise floor.
        // Cap the threshold below the quietest useful fraction of the peak.
        let mut sorted = levels.clone();
        let at = sorted.len() / 5;
        let (_, floor, _) = sorted.select_nth_unstable_by(at, f32::total_cmp);
        let threshold = (*floor * 2.5).min(peak * 0.18).max(1e-5);
        let first = levels.iter().position(|&level| level >= threshold)?;
        let last = levels.iter().rposition(|&level| level >= threshold)?;
        let pad = rate as usize / 40;
        let start = (first * window).saturating_sub(pad);
        let end = ((last + 1) * window + pad).min(frames.len());
        Some(Self {
            rate,
            channels,
            frames: frames[start..end].into(),
        })
    }

    pub(crate) fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.rate)
    }

    fn playback(&self) -> Result<Arc<[Frame]>, String> {
        if self.rate == SAMPLE_RATE {
            Ok(self.frames.clone())
        } else {
            nada_core::resample_frames(&self.frames, self.rate, SAMPLE_RATE).map(Into::into)
        }
    }

    fn clip(&self, sound: &str, beat: f64, tempo: f64) -> AudioClip {
        AudioClip {
            start_beats: beat,
            length_beats: self.seconds() * tempo / 60.,
            sound: sound.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct VoicePhrase {
    // At 60 BPM the beat positions are seconds, so the same seed fits the chosen project tempo.
    rhythm: Vec<SpeechOnset>,
    melody: Vec<TunedNote>,
}

impl VoicePhrase {
    pub(crate) fn analyse(frames: &[Frame]) -> Self {
        Self {
            rhythm: Self::analyse_rhythm(frames),
            melody: cadence::analyse_melody(frames, 60.),
        }
    }

    fn analyse_rhythm(frames: &[Frame]) -> Vec<SpeechOnset> {
        let mut analysis = cadence::analyse_audio(frames, 60.);
        if analysis.onsets.is_empty() {
            analysis.onsets.push(SpeechOnset {
                beat: 0.,
                length_beats: analysis.total_beats,
                strength: 0.75,
                pitch_hz: None,
            });
        }
        analysis.onsets
    }

    pub(crate) fn rhythm(&self, tempo: f64) -> Vec<SpeechOnset> {
        let scale = tempo / 60.;
        self.rhythm
            .iter()
            .map(|o| SpeechOnset {
                beat: o.beat * scale,
                length_beats: o.length_beats * scale,
                ..*o
            })
            .collect()
    }

    pub(crate) fn melody(&self, tempo: f64) -> Vec<TunedNote> {
        let scale = tempo / 60.;
        self.melody
            .iter()
            .map(|n| TunedNote {
                start_beats: n.start_beats * scale,
                length_beats: n.length_beats * scale,
                ..*n
            })
            .collect()
    }

    pub(crate) fn notes(&self, tempo: f64, pitch: u8, rhythm: bool) -> Vec<TunedNote> {
        if !rhythm && !self.melody.is_empty() {
            return self.melody(tempo);
        }
        self.rhythm(tempo)
            .iter()
            .map(|o| TunedNote {
                start_beats: o.beat,
                length_beats: o.length_beats,
                pitch,
                cents: 0.,
                velocity: f64::from(o.strength).clamp(0.25, 0.95),
            })
            .collect()
    }
}

#[derive(Clone)]
pub(crate) struct VoiceSeed {
    pub wav: Arc<[u8]>,
    pub seconds: f64,
    pub playback: Arc<[Frame]>,
    pub phrase: VoicePhrase,
    pub assets: nada_core::Assets,
}

impl VoiceSeed {
    fn new(take: VoiceTake) -> Result<Self, String> {
        let playback = take.playback()?;
        let phrase = VoicePhrase::analyse(&playback);
        let assets = nada_core::Assets::from_recording(
            START_SOUND,
            &voice_sound(START_SOUND).file,
            playback.clone(),
        )?;
        Ok(Self {
            wav: crate::project_io::voice_wave(&take)?,
            seconds: take.seconds(),
            playback,
            phrase,
            assets,
        })
    }
}

pub(crate) fn can_record_track(kind: Option<&str>) -> bool {
    matches!(
        kind,
        None | Some("sampler" | "texture" | "chimera" | "drums")
    )
}

pub(crate) fn voice_sound(name: &str) -> Sound {
    Sound {
        file: format!("sounds/{name}.wav"),
        ..Default::default()
    }
}

impl Studio {
    pub(crate) fn voice_mic_button(
        &mut self,
        ui: &mut Ui,
        target: VoiceTarget,
        idle_label: &str,
        hover_title: &str,
        hover_body: &str,
    ) {
        let elapsed = self
            .voice_mic
            .active
            .as_ref()
            .filter(|active| active.target == target)
            .map(|active| active.started_at.elapsed().as_secs_f32());
        let enabled = elapsed.is_some()
            || (!self.voice_mic.busy() && self.audio_capture.is_none() && self.take.is_none());
        let input = elapsed.map(|seconds| {
            let pulse = (1. + (seconds * std::f32::consts::TAU).sin()) * 0.5;
            let peak = self
                .position
                .input
                .map_or(0., |frame| frame[0].max(frame[1]));
            (pulse, peak.max(0.).sqrt())
        });
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                glyphs::microphone(ui, idle_label, hover_title, input)
            })
            .inner;
        self.note_hover(
            &response,
            hover_title,
            hover_body,
            Some("Klik opnieuw of druk op Esc om te stoppen."),
        );
        if !self.info_view {
            response.clone().on_hover_text(hover_body);
        }
        if response.clicked() {
            if elapsed.is_some() {
                self.finish_voice_mic();
            } else {
                self.start_voice_mic(target);
            }
        }
    }

    pub(crate) fn agent_idea_pending(&self) -> bool {
        self.voice_mic
            .pending_target
            .as_ref()
            .is_some_and(|request| request.target == VoiceTarget::AgentIdea)
            || self
                .voice_mic
                .processing
                .as_ref()
                .is_some_and(|job| job.request.target == VoiceTarget::AgentIdea)
    }

    pub(crate) fn clear_agent_idea_capture(&mut self) {
        if self.agent_idea_pending() {
            self.finish_voice_mic();
            if let Some(request) = &mut self.voice_mic.pending_target {
                request.discarded = true;
            }
            if let Some(job) = &mut self.voice_mic.processing {
                job.request.discarded = true;
            }
        }
    }

    fn start_voice_mic(&mut self, target: VoiceTarget) {
        if self.voice_mic.busy() || self.audio_capture.is_some() || self.take.is_some() {
            return;
        }
        let beat = if self.running {
            self.position.beat
        } else {
            self.cue
        };
        let project = self.doc.as_ref().map(|doc| doc.dir.clone());
        self.stop_all_auditions();
        if self.running {
            self.set_transport(false);
        }
        if self
            .audio
            .send(AudioCommand::Capture(None, None, beat))
            .is_err()
        {
            self.voice_capture_failed(NO_MIC.into());
            return;
        }
        self.voice_mic.active = Some(ActiveVoiceCapture {
            target: target.clone(),
            started_at: Instant::now(),
        });
        self.voice_mic.pending_target = Some(PendingVoice {
            target,
            project,
            beat,
            discarded: false,
        });
        self.notice("Microfoon neemt op · klik opnieuw of druk op Esc");
    }

    pub(crate) fn finish_voice_mic(&mut self) {
        if self.voice_mic.active.take().is_some() {
            if self.audio.send(AudioCommand::FinishCapture).is_ok() {
                self.notice("Opname wordt verwerkt…");
            } else {
                self.voice_capture_failed(NO_MIC.into());
            }
        }
    }

    pub(crate) fn voice_stop_button(&mut self, ui: &mut Ui) {
        let Some(active) = &self.voice_mic.active else {
            return;
        };
        let seconds = active.started_at.elapsed().as_secs_f32();
        let pulse = (1. + (seconds * std::f32::consts::TAU).sin()) * 0.5;
        if glyphs::button(
            ui,
            Glyph::Mic,
            &format!("● Stop opname ({}s)", seconds as u64),
            true,
            pulse,
        )
        .clicked()
        {
            self.finish_voice_mic();
        }
    }

    pub(crate) fn voice_mic_tick(&mut self, ctx: &eframe::egui::Context) {
        if self.voice_mic.active.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                self.panic_silence();
            }
        }
        let result = self
            .voice_mic
            .processing
            .as_ref()
            .filter(|job| {
                !self.pending
                    || job.request.target == VoiceTarget::StartSeed
                    || job.request.discarded
            })
            .and_then(|job| match job.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("De opname kon niet worden verwerkt.".into()))
                }
            });
        if let Some(result) = result
            && let Some(job) = self.voice_mic.processing.take()
        {
            self.complete_voice_capture(job.request, result);
        }
    }

    pub(crate) fn voice_document_reset(&mut self) {
        if let Some(pending) = &mut self.voice_mic.pending_target
            && pending.target != VoiceTarget::StartSeed
        {
            pending.discarded = true;
        }
        self.finish_voice_mic();
        if let Some(job) = &mut self.voice_mic.processing {
            job.request.discarded |= job.request.target != VoiceTarget::StartSeed;
        }
    }

    pub(crate) fn voice_capture_failed(&mut self, message: String) {
        let voice = self.voice_mic.pending_target.take();
        self.voice_mic.active = None;
        if voice.is_none_or(|pending| !pending.discarded) {
            self.error(message);
        }
    }

    pub(crate) fn voice_captured(&mut self, capture: Capture, ctx: &eframe::egui::Context) {
        self.voice_mic.active = None;
        if let Some(request) = self
            .voice_mic
            .pending_target
            .take()
            .filter(|request| !request.discarded)
        {
            let (send, result) = mpsc::channel();
            let ctx = ctx.clone();
            let job_request = request.clone();
            thread::spawn(move || {
                let _ = send.send(PreparedVoice::new(&job_request, capture));
                ctx.request_repaint();
            });
            self.voice_mic.processing = Some(VoiceJob { request, result });
            self.notice("Opname wordt verwerkt…");
        }
    }

    fn complete_voice_capture(
        &mut self,
        request: PendingVoice,
        result: Result<PreparedVoice, String>,
    ) {
        if request.discarded {
            return;
        }
        if request.target != VoiceTarget::StartSeed
            && request.project.as_deref() != self.doc.as_ref().map(|doc| doc.dir.as_path())
        {
            self.error("Het stuk is gewisseld tijdens de opname.");
            return;
        }
        if let Err(error) = result.and_then(|take| self.complete_voice_mic_take(request, take)) {
            self.error(error);
        }
    }

    fn complete_voice_mic_take(
        &mut self,
        request: PendingVoice,
        take: PreparedVoice,
    ) -> Result<(), String> {
        let doc = self.doc.clone();
        let tempo = doc
            .as_ref()
            .map_or_else(|| Project::default().tempo_bpm, |doc| doc.project.tempo_bpm);
        match take {
            PreparedVoice::AgentIdea(frames) => self.add_spoken_agent_idea(frames),
            PreparedVoice::Start(seed) => {
                self.release_audition(&AuditionOwner::StartVoice);
                self.obsidian.voice_seed = Some(seed);
                self.notice("Je stem staat klaar bij je verhaal.");
            }
            PreparedVoice::Rhythm(phrase) => {
                self.guide.crafter.spec.vocal_rhythm = phrase.rhythm(tempo);
                self.notice("Je stemritme staat klaar in de Crafter.");
            }
            PreparedVoice::Melody(phrase) => {
                let notes = phrase.melody(tempo);
                if notes.is_empty() {
                    return Err(
                        "Geen toonhoogte gevonden. Neurie een paar tonen en probeer opnieuw."
                            .into(),
                    );
                }
                self.guide.crafter.spec.vocal_melody = notes;
                self.notice("Je melodie staat klaar in de Crafter.");
            }
            PreparedVoice::Kweek(ground, phrase, frames) => {
                self.kweek.keep_voice(ground, None, phrase, Some(frames));
                self.notice("Je stem staat klaar bij Jouw lijn.");
            }
            PreparedVoice::Ear(phrase) => {
                let mut project = doc
                    .as_ref()
                    .map_or_else(Project::default, |doc| doc.project.clone());
                let pitch = crate::organism_keys::piece_pitches(&project, request.beat)[0].note;
                let notes = phrase.notes(tempo, pitch, false);
                let name = crate::ear::add_ear_track(
                    &mut project,
                    cadence::melody_clip(&notes, request.beat),
                );
                if self.keep_kweek_project(project) {
                    if doc.is_some() {
                        self.select(Channel::Track(name), Some(0));
                    }
                    self.notice("Je stem staat als speelbare noten op Ear.");
                }
            }
            PreparedVoice::Asset(take) => {
                let doc = doc.ok_or("Open een stuk om deze opname te gebruiken.")?;
                self.save_voice_edit(doc, request.target, take, request.beat)?;
            }
        }
        Ok(())
    }

    fn save_voice_edit(
        &mut self,
        doc: Arc<Document>,
        target: VoiceTarget,
        take: VoiceTake,
        beat: f64,
    ) -> Result<(), String> {
        let mut project = doc.project.clone();
        let name = model::unique("stem", |name| {
            project.sounds.contains_key(name) || doc.dir.join(voice_sound(name).file).exists()
        });
        project.sounds.insert(name.clone(), voice_sound(&name));
        match &target {
            VoiceTarget::StudioTrack(track) => {
                bind_track(&mut project, track, None, &name, &take, beat)?
            }
            VoiceTarget::StudioDrumPad(track, pad) => {
                bind_track(&mut project, track, Some(*pad), &name, &take, beat)?
            }
            VoiceTarget::SongkitsVoiceDna => {
                cadence::add_voice_neural_drone(&mut project, &name)?;
            }
            _ => {}
        }
        project.validate()?;
        let next = Arc::new(doc.with_project(project.clone()));
        self.file
            .send(Command::RecordVoice(
                doc,
                Box::new(project),
                target,
                name,
                take,
            ))
            .map_err(|e| e.to_string())?;
        self.doc = Some(next);
        self.pending = true;
        self.preview_at = None;
        Ok(())
    }

    pub(crate) fn voice_saved(
        &mut self,
        target: VoiceTarget,
        dir: &Path,
        name: String,
        phrase: Option<VoicePhrase>,
    ) {
        let Some(doc) = self
            .doc
            .clone()
            .filter(|doc| doc.dir == dir && doc.project.sounds.contains_key(&name))
        else {
            return;
        };
        let message = match target {
            VoiceTarget::GuideCrafterLayer => {
                self.guide.crafter.attach(name);
                "Je stem is de bron van de neurale laag."
            }
            VoiceTarget::KweekSpecimen(ground) => {
                if let Some(phrase) = phrase {
                    self.kweek.keep_voice(ground, Some(name), phrase, None);
                }
                "Je stem staat klaar bij Jouw lijn."
            }
            VoiceTarget::SongkitsVoiceDna => {
                self.songkits.own_sound_dna = Some(name);
                "Je stem klinkt mee als Chimera-laag."
            }
            VoiceTarget::PaintCanvas => {
                self.paint_sound(&doc, &name);
                "Je stem is opgeslagen. Het spectrogram wordt geopend."
            }
            VoiceTarget::StudioTrack(_) | VoiceTarget::StudioDrumPad(..) => {
                "Je stem staat op het spoor."
            }
            _ => "Je stem staat bij Sounds.",
        };
        self.notice(message);
    }
}

fn bind_track(
    project: &mut Project,
    track: &str,
    pad: Option<u8>,
    sound: &str,
    take: &VoiceTake,
    beat: f64,
) -> Result<(), String> {
    let target = project
        .tracks
        .get_mut(track)
        .ok_or("Het opnamespoor is verdwenen.")?;
    match target.instrument.as_mut() {
        None if pad.is_none() => {
            target
                .clips
                .push(Clip::Audio(take.clip(sound, beat, project.tempo_bpm)))
        }
        Some(device) if device.kind == "drums" => {
            let pad = pad
                .or_else(|| {
                    (36..=127)
                        .chain(0..36)
                        .find(|n| !device.pads.contains_key(&n.to_string()))
                })
                .ok_or("Alle drumpads zijn bezet. Kies in het Rack welke pad je wilt opnemen.")?;
            device.pads.entry(pad.to_string()).or_default().sound = sound.into();
        }
        Some(device) if pad.is_none() && matches!(device.kind.as_str(), "sampler" | "texture") => {
            device.sound = Some(sound.into());
        }
        Some(device) if pad.is_none() && device.kind == "chimera" => {
            if device.corners.is_empty() {
                device.corners = DEFAULT_CORNERS.map(|a| a.key().into()).into();
            }
            let corner = device
                .corners
                .iter()
                .position(|c| Archetype::from_key(c).is_some())
                .unwrap_or(0);
            device.corners[corner] = sound.into();
        }
        _ => return Err("Dit spoor kan de opname niet meer gebruiken.".into()),
    }
    Ok(())
}

pub(crate) fn apply_start_voice(
    tempo: f64,
    seed: &VoiceSeed,
    spec: &mut nada_core::rigs::SoundCraftSpec,
) {
    spec.vocal_melody = seed.phrase.melody(tempo);
    if spec.vocal_melody.is_empty() {
        spec.vocal_rhythm = seed.phrase.rhythm(tempo);
    }
    spec.voice_sample_name = Some(START_SOUND.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyphs::EMBER;
    use crate::{
        AudioEvent, MainMode,
        project_io::{self, LaunchMode, Worker},
        test_ui::{TestUi, text_rect},
    };
    use eframe::egui::{self, FullOutput, Pos2, Shape};
    use nada_core::{Session, project::parse_tuned_notes, rigs::build_crafted_track};
    use std::{fs, io::Cursor};

    const RATE: u32 = 44_100;

    fn hum() -> Capture {
        let mut frames = vec![[0.; 2]; RATE as usize / 3];
        for (offset, frequency, duration) in
            [(0., 440., 0.22), (0.39, 440., 0.21), (0.81, 440., 0.24)]
        {
            let start = RATE as usize / 3 + (offset * f64::from(RATE)) as usize;
            let length = (duration * f64::from(RATE)) as usize;
            frames.resize(start, [0.; 2]);
            frames.extend((0..length).map(|i| {
                let env = (i.min(length - i) as f32 / 550.).min(1.);
                let phase = std::f32::consts::TAU * frequency * i as f32 / RATE as f32;
                [0.18 * env * phase.sin(); 2]
            }));
        }
        frames.resize(frames.len() + RATE as usize / 3, [0.; 2]);
        Capture {
            base: None,
            track: None,
            beat: 0.,
            rate: RATE,
            channels: 1,
            frames,
        }
    }

    fn send_take(ui: &mut TestUi, take: Capture) {
        ui.audio_events.send(AudioEvent::CaptureEnded).unwrap();
        ui.audio_events.send(AudioEvent::Captured(take)).unwrap();
        ui.studio.poll(&ui.ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.voice_mic.processing.is_some() {
            assert!(Instant::now() < deadline, "voice processing timed out");
            ui.studio.voice_mic_tick(&ui.ctx);
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn route(ui: &mut TestUi, target: VoiceTarget) {
        ui.studio.start_voice_mic(target);
        assert!(
            ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::Capture(None, None, _)))
        );
        ui.studio.finish_voice_mic();
        assert!(
            ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::FinishCapture))
        );
        send_take(ui, hum());
        assert!(!ui.studio.voice_mic.busy());
        assert!(!ui.studio.fault, "{}", ui.studio.status);
    }

    fn text_with_color(output: &FullOutput, prefix: &str, color: egui::Color32) -> Pos2 {
        fn locate(shape: &Shape, prefix: &str, color: egui::Color32) -> Option<Pos2> {
            match shape {
                Shape::Text(text)
                    if text.galley.text().starts_with(prefix)
                        && text
                            .galley
                            .job
                            .sections
                            .iter()
                            .any(|part| part.format.color == color) =>
                {
                    Some(text.visual_bounding_rect().center())
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|shape| locate(shape, prefix, color)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| locate(&shape.shape, prefix, color))
            .expect(prefix)
    }

    fn play_some(project: &Project, dir: &Path, beat: f64) {
        let session = Session::from_text(dir, &project.to_text().unwrap()).unwrap();
        let mut engine = session.engine(None).unwrap();
        let start = engine.frames_at(beat) as usize;
        let mut output = vec![[0.; 2]; start + SAMPLE_RATE as usize / 2];
        engine.render(&mut output);
        assert!(
            output[start..]
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 1e-4)
        );
    }

    struct TestProject(PathBuf);

    impl TestProject {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nada-mic-{}-{}",
                std::process::id(),
                crate::vibes::fresh_salt()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn open(
            &self,
            ui: &mut TestUi,
            project: &Project,
        ) -> (Worker, mpsc::Receiver<AudioCommand>) {
            nada_core::new_project_from_text(&self.0, &project.to_text().unwrap()).unwrap();
            let (send, audio) = mpsc::channel();
            let mut worker = Worker::for_test(send);
            self.run(ui, &mut worker, Command::Open(self.0.clone()));
            (worker, audio)
        }

        fn run(&self, ui: &mut TestUi, worker: &mut Worker, command: Command) {
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap();
            ui.studio.poll(&ui.ctx);
            assert!(!ui.studio.fault, "{}", ui.studio.status);
        }

        fn save_take(&self, ui: &mut TestUi, worker: &mut Worker, target: VoiceTarget) -> String {
            let before = ui.studio.doc.as_ref().unwrap().project.clone();
            route(ui, target);
            let command = ui
                .commands
                .try_iter()
                .find(|cmd| matches!(cmd, Command::RecordVoice(..)))
                .expect("a single voice edit");
            self.run(ui, worker, command);
            let doc = ui.studio.doc.as_ref().unwrap();
            let name = doc
                .project
                .sounds
                .keys()
                .find(|name| !before.sounds.contains_key(*name))
                .unwrap()
                .clone();
            let wave =
                hound::WavReader::open(self.0.join(&doc.project.sounds[&name].file)).unwrap();
            assert_eq!((wave.spec().sample_rate, wave.spec().channels), (RATE, 1));
            assert!((RATE..RATE * 115 / 100).contains(&wave.duration()));
            let after = doc.project.clone();
            self.run(ui, worker, Command::Undo(false));
            assert_eq!(ui.studio.doc.as_ref().unwrap().project, before);
            self.run(ui, worker, Command::Undo(true));
            assert_eq!(ui.studio.doc.as_ref().unwrap().project, after);
            name
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_click_interrupts_audition_and_the_ember_stop_button_finishes() {
        let mut ui = TestUi::new();
        ui.studio
            .audition_oneshot(AuditionOwner::SoundLibrary, vec![[0.1; 2]; 96_000].into());
        let idle = ui.draw(vec![]);
        ui.audio.try_iter().for_each(drop);
        ui.click(text_rect(&idle, "Neurie je begin").center());
        let commands: Vec<_> = ui.audio.try_iter().collect();
        let quiet = commands
            .iter()
            .position(|cmd| matches!(cmd, AudioCommand::Audition(None)))
            .unwrap();
        let capture = commands
            .iter()
            .position(|cmd| matches!(cmd, AudioCommand::Capture(None, None, _)))
            .unwrap();
        assert!(quiet < capture && ui.studio.audition.owner().is_none());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::StartSeed
        );

        let active = ui.draw(vec![]);
        let stop = text_with_color(&active, "Stop", EMBER);
        ui.click(stop);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
        );
        assert!(ui.studio.voice_mic.active.is_none());
        assert!(ui.studio.voice_mic.busy());
    }

    #[test]
    fn starting_a_voice_take_interrupts_a_running_start_sketch() {
        let mut ui = TestUi::new();
        ui.studio
            .audition_loop(AuditionOwner::StartSketch, Arc::from([[0.2; 2]; 24]));
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::AuditionLoop(_))
        ));
        ui.studio.start_voice_mic(VoiceTarget::StartSeed);
        assert!(ui.studio.audition.owner().is_none());
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Audition(None))
        ));
        assert!(matches!(
            ui.audio.try_recv(),
            Ok(AudioCommand::Capture(None, None, _))
        ));
    }

    #[test]
    fn status_bar_stops_the_mic_after_switching_kweek_ground() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neem je lijn op").center());
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Melodie").center());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );
        let out = ui.draw(vec![]);
        let stop = text_with_color(&out, "● Stop opname (", EMBER);
        assert!(stop.y > ui.size.y - 27.);
        ui.click(stop);
        assert!(ui.studio.voice_mic.active.is_none());
        assert_eq!(
            ui.audio
                .try_iter()
                .filter(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                .count(),
            1
        );
    }

    #[test]
    fn leaving_start_for_kweek_or_an_existing_project_finishes_its_voice_take() {
        for leave in [
            |ui: &mut TestUi| ui.studio.switch_main_mode(MainMode::Kweek),
            |ui: &mut TestUi| ui.studio.open_document("recent".into()),
            |ui: &mut TestUi| {
                // An open sent from another entry point still stops when the document arrives.
                let mut maker = TestUi::new();
                let doc = maker.open_empty_project();
                ui.replies
                    .send(project_io::Event::Loaded(doc, true, LaunchMode::Normal))
                    .unwrap();
                ui.studio.poll(&ui.ctx);
            },
        ] {
            let mut ui = TestUi::new();
            ui.studio.start_voice_mic(VoiceTarget::StartSeed);
            leave(&mut ui);
            assert!(ui.studio.voice_mic.active.is_none());
            assert_eq!(
                ui.audio
                    .try_iter()
                    .filter(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                    .count(),
                1
            );
            send_take(&mut ui, hum());
            assert!(ui.studio.obsidian.voice_seed.is_some());
            assert!(!ui.studio.voice_mic.busy());
        }
    }

    #[test]
    fn other_mics_are_disabled_while_recording_and_project_switch_discards_the_take() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let doc = ui.open_empty_project();
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neem je lijn op").center());
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );
        ui.audio.try_iter().for_each(drop);
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Neurie").center());
        assert!(
            ui.audio
                .try_iter()
                .all(|cmd| !matches!(cmd, AudioCommand::Capture(..)))
        );
        assert_eq!(
            ui.studio.voice_mic.active.as_ref().unwrap().target,
            VoiceTarget::KweekSpecimen(Ground::Rhythm)
        );

        // Even a reload of the same path replaces the document the take belongs to.
        ui.replies
            .send(project_io::Event::Loaded(
                doc.clone(),
                true,
                LaunchMode::Normal,
            ))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
        );
        send_take(&mut ui, hum());
        assert!(!ui.studio.voice_mic.busy());
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(
            ui.commands
                .try_iter()
                .all(|cmd| !matches!(cmd, Command::RecordVoice(..)))
        );
    }

    #[test]
    fn start_hum_and_story_carry_the_trimmed_wave_crafted_part_and_chat_into_kweek() {
        let mut ui = TestUi::new();
        let story = "Wind door het lege huis.";
        ui.studio.obsidian.story = story.into();
        route(&mut ui, VoiceTarget::StartSeed);
        let seed = ui.studio.obsidian.voice_seed.as_ref().unwrap();
        let wav = hound::WavReader::new(Cursor::new(&seed.wav)).unwrap();
        assert_eq!(wav.spec().sample_rate, RATE);
        assert!(seed.seconds > 1.04 && seed.seconds < 1.14);
        assert!(seed.phrase.melody(120.).iter().any(|note| note.pitch == 69));
        let voice_link = format!("Stem · {:.1}s", seed.seconds);
        let heard = seed.playback.clone();
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Luister naar je stem").center());
        assert!(ui.audio.try_iter().any(|cmd| matches!(cmd, AudioCommand::Audition(Some(frames)) if Arc::ptr_eq(&frames, &heard))));

        let requests = crate::agent_nada::mock_worker(&mut ui.studio);
        ui.studio.agent_nada.open = true;
        let prompt = "Hoe kan ik het ritme kruisen?";
        let answer = "Voeg een tweede puls toe.";
        assert!(ui.studio.ask_agent_nada(&ui.ctx, prompt.into()));
        let (mut request, reply) = requests.try_recv().unwrap();
        let chat_id = request.conversation.session_id();
        request.conversation.record_local_reply(prompt, answer);
        reply
            .send(crate::cloud::Reply::Done(Ok(crate::cloud::Completed::new(
                request.conversation,
                nada_agent::Outcome {
                    answer: answer.into(),
                    committed: false,
                    usage: Default::default(),
                    pending: None,
                    studio_actions: Vec::new(),
                },
            ))))
            .unwrap();
        ui.size.y = 1440.;
        ui.ctx.all_styles_mut(|style| style.animation_time = 0.);
        for label in ["2. Eerste klank", &voice_link] {
            let out = ui.draw(vec![]);
            ui.click(text_rect(&out, label).center());
        }
        assert!(ui.audio.try_iter().any(|cmd| matches!(cmd, AudioCommand::Audition(Some(frames)) if Arc::ptr_eq(&frames, &heard))));
        for label in [
            "18 Klanken",
            "Adem & Stem",
            "Bamboe met hoorbare adem",
            "Beweging & FX",
            "3-3-2 tred",
            "Warme herinnering",
        ] {
            let out = ui.draw(vec![]);
            ui.click(text_rect(&out, label).center());
        }
        let out = ui.draw(vec![]);
        let key = crate::test_ui::text_rects(&out, "D groot");
        ui.click(key.last().unwrap().center());
        for label in ["D klein", "Houtlichaam"] {
            let out = ui.draw(vec![]);
            ui.click(text_rect(&out, label).center());
        }
        let draft = ui.studio.obsidian.project();
        assert_eq!(draft.key, "D minor");
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "D↑").center());
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|cmd| match cmd {
                AudioCommand::Audition(Some(frames))
                    if frames.len() == (SAMPLE_RATE * 5 / 4) as usize =>
                {
                    Some(frames)
                }
                _ => None,
            }) {
                assert!(frames.iter().flatten().any(|x| x.abs() > 0.01));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "recorded voice pad did not render"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        for label in ["3. Werkplek", "Kweek"] {
            let out = ui.draw(vec![]);
            ui.click(text_rect(&out, label).center());
        }
        let (project, mode, wave) = ui
            .commands
            .try_iter()
            .find_map(|cmd| match cmd {
                Command::NewStory(project, mode, Some(wave)) => Some((project, mode, wave)),
                _ => None,
            })
            .expect("Kweek opens a new project with the Start voice");
        assert_eq!(mode, LaunchMode::StoryKweek);
        assert_eq!(project.story.as_deref(), Some(story));
        assert_eq!(project.tempo_bpm, 92.);
        assert_eq!(project.key, "D minor");
        let dir = TestProject::new();
        project_io::new_story(&dir.0, &project, Some(&wave)).unwrap();
        let text = project.to_text().unwrap();
        let session = Session::for_studio(&dir.0, &text).unwrap();
        let doc = Arc::new(Document::new(dir.0.clone(), text, &session));
        ui.replies
            .send(project_io::Event::Loaded(doc, true, mode))
            .unwrap();
        let out = ui.draw(vec![]);
        assert_eq!(ui.studio.main_mode, MainMode::Kweek);
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, *project);
        assert_eq!(
            ui.studio.guide.crafter.spec.organic_layer,
            nada_core::rigs::OrganicLayer::WoodBridgeBody
        );
        assert_eq!(ui.studio.agent_nada.conversation.session_id(), chat_id);
        text_rect(&out, answer);
        text_rect(&out, &format!("{} · Frase 1", project.order[0]));
        assert_eq!(
            nada_agent::Conversation::load(&dir.0)
                .unwrap()
                .visible_turns(),
            [(prompt.into(), answer.into())]
        );
        assert_eq!(
            fs::read(dir.0.join(&project.sounds[START_SOUND].file)).unwrap(),
            &*wave
        );
        let part = &project.tracks[&project.order[0]];
        let Clip::Notes(clip) = &part.clips[0] else {
            panic!("expected a crafted phrase")
        };
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert!(notes.len() >= 3 && notes.iter().all(|note| note.pitch == 69));
        let layer = project.tracks[&project.order[1]]
            .instrument
            .as_ref()
            .unwrap();
        assert!(layer.corners.iter().any(|name| name == START_SOUND));
        play_some(&project, &dir.0, 0.);
    }

    #[test]
    fn guide_records_cadence_melody_and_a_playable_sample_weave() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());
        let tempo = ui.studio.doc.as_ref().unwrap().project.tempo_bpm;

        route(&mut ui, VoiceTarget::GuideCrafterRhythm);
        let spec = &ui.studio.guide.crafter.spec;
        assert_eq!(spec.vocal_rhythm.len(), 3);
        let mut rhythm = Project::default();
        let track = build_crafted_track(&mut rhythm, spec);
        let Clip::Notes(clip) = &rhythm.tracks[&track].clips[0] else {
            panic!("expected rhythm notes")
        };
        let actual = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(
            actual
                .iter()
                .map(|note| note.start_beats)
                .collect::<Vec<_>>(),
            spec.vocal_rhythm
                .iter()
                .map(|onset| onset.beat)
                .collect::<Vec<_>>()
        );
        assert!((actual[2].start_beats - actual[0].start_beats - 0.81 * tempo / 60.).abs() < 0.1);

        route(&mut ui, VoiceTarget::GuideCrafterMelody);
        let notes = &ui.studio.guide.crafter.spec.vocal_melody;
        assert_eq!(notes.len(), 3);
        assert!(
            notes
                .iter()
                .all(|note| note.pitch == 69 && note.cents.abs() < 5.)
        );

        let name = dir.save_take(&mut ui, &mut worker, VoiceTarget::GuideCrafterLayer);
        let spec = &ui.studio.guide.crafter.spec;
        assert_eq!(spec.sample_name.as_deref(), Some(name.as_str()));
        assert_eq!(
            spec.organic_layer,
            nada_core::rigs::OrganicLayer::NeuralSampleWeave
        );
        let mut project = ui.studio.doc.as_ref().unwrap().project.clone();
        build_crafted_track(&mut project, spec);
        assert!(
            project.tracks.values().any(|track| track
                .instrument
                .as_ref()
                .unwrap()
                .corners
                .contains(&name))
        );
        play_some(&project, &dir.0, 0.);
    }

    #[test]
    fn kweek_hum_becomes_own_line_before_and_after_a_project_and_ear_lifts_playable_notes() {
        let mut ui = TestUi::new();
        ui.studio.main_mode = MainMode::Kweek;
        let out = ui.draw(vec![]);
        ui.click(text_rect(&out, "Melodie").center());
        for project in [false, true] {
            let dir = TestProject::new();
            let worker = if project {
                let (mut worker, audio) = dir.open(&mut ui, &Project::default());
                dir.save_take(
                    &mut ui,
                    &mut worker,
                    VoiceTarget::KweekSpecimen(Ground::Melody),
                );
                Some((worker, audio))
            } else {
                route(&mut ui, VoiceTarget::KweekSpecimen(Ground::Melody));
                assert!(
                    ui.commands
                        .try_iter()
                        .all(|cmd| !matches!(cmd, Command::RecordVoice(..)))
                );
                None
            };
            let out = ui.draw(vec![]);
            text_rect(&out, "Je stem");
            let hint = text_rect(&out, "Jouw lijn");
            ui.audio.try_iter().for_each(drop);
            ui.click(hint.center());
            assert!(ui.audio.try_iter().any(|cmd| matches!(cmd, AudioCommand::Audition(Some(frames)) if frames.len() > SAMPLE_RATE as usize && frames.iter().any(|f| f[0].abs() > 0.1))));

            if worker.is_none() {
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Glijdende stemlijn").center());
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Behoud").center());
                let candidate = ui
                    .commands
                    .try_iter()
                    .find_map(|cmd| match cmd {
                        Command::NewKweek(project) => Some(project),
                        _ => None,
                    })
                    .expect("the recorded line can seed a new Kweek part");
                let track = &candidate.tracks[&candidate.order[0]];
                let Clip::Notes(clip) = &track.clips[0] else {
                    panic!("expected a grown line")
                };
                assert!(
                    parse_tuned_notes(&clip.notes)
                        .unwrap()
                        .iter()
                        .any(|note| note.pitch == 69)
                );
            }
            if let Some((mut worker, _audio)) = worker {
                ui.studio.cue = 3.25;
                let out = ui.draw(vec![]);
                ui.click(text_rect(&out, "Neurie").center());
                assert!(matches!(
                    ui.studio.voice_mic.active.as_ref().map(|a| &a.target),
                    Some(VoiceTarget::EarHum)
                ));
                ui.draw(vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
                assert!(
                    ui.audio
                        .try_iter()
                        .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
                );
                send_take(&mut ui, hum());
                let edit = ui
                    .commands
                    .try_iter()
                    .find(|cmd| matches!(cmd, Command::Edit(..)))
                    .unwrap();
                dir.run(&mut ui, &mut worker, edit);
                let doc = ui.studio.doc.as_ref().unwrap();
                let Clip::Notes(clip) = &doc.project.tracks["Ear"].clips[0] else {
                    panic!("expected an Ear note clip")
                };
                assert_eq!(clip.start_beats, 3.25);
                assert!(
                    parse_tuned_notes(&clip.notes)
                        .unwrap()
                        .iter()
                        .all(|note| note.pitch == 69)
                );
                play_some(&doc.project, &dir.0, 3.25);
                dir.run(&mut ui, &mut worker, Command::Undo(false));
                assert!(
                    !ui.studio
                        .doc
                        .as_ref()
                        .unwrap()
                        .project
                        .tracks
                        .contains_key("Ear")
                );
            }
        }
    }

    #[test]
    fn studio_sound_targets_bind_in_one_edit_at_the_original_track_and_beat() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let mut project = Project::default();
        let fixture = VoiceTake::trim(hum()).unwrap();
        fs::create_dir(dir.0.join("sounds")).unwrap();
        fs::write(
            dir.0.join("sounds/reference.wav"),
            &*project_io::voice_wave(&fixture).unwrap(),
        )
        .unwrap();
        project
            .sounds
            .insert("reference".into(), voice_sound("reference"));
        for kind in ["sampler", "texture", "chimera", "drums"] {
            let device = model::device(kind, &project.sounds);
            model::add_track(&mut project, kind, Some(device));
        }
        model::add_track(&mut project, "Spraak", None);
        let (mut worker, _audio) = dir.open(&mut ui, &project);
        for kind in ["sampler", "texture", "chimera", "drums", "Spraak"] {
            ui.studio.cue = 4.25;
            let target = if kind == "drums" {
                VoiceTarget::StudioDrumPad(kind.into(), 45)
            } else {
                VoiceTarget::StudioTrack(kind.into())
            };
            let name = dir.save_take(&mut ui, &mut worker, target);
            let track = &ui.studio.doc.as_ref().unwrap().project.tracks[kind];
            match kind {
                "Spraak" => {
                    let Clip::Audio(clip) = &track.clips[0] else {
                        panic!("expected audio clip")
                    };
                    assert_eq!(clip.start_beats, 4.25);
                    assert_eq!(clip.sound, name);
                }
                "chimera" => assert!(track.instrument.as_ref().unwrap().corners.contains(&name)),
                "drums" => assert_eq!(track.instrument.as_ref().unwrap().pads["45"].sound, name),
                _ => assert_eq!(
                    track.instrument.as_ref().unwrap().sound.as_deref(),
                    Some(name.as_str())
                ),
            }
        }
        let name = dir.save_take(&mut ui, &mut worker, VoiceTarget::Sounds);
        assert!(
            ui.studio
                .doc
                .as_ref()
                .unwrap()
                .assets
                .sound_frames(&name)
                .is_some()
        );
    }

    #[test]
    fn songkits_and_paint_get_the_committed_voice_sound() {
        let mut ui = TestUi::new();
        let dir = TestProject::new();
        let (mut worker, _audio) = dir.open(&mut ui, &Project::default());

        let songkit = dir.save_take(&mut ui, &mut worker, VoiceTarget::SongkitsVoiceDna);
        assert_eq!(
            ui.studio.songkits.own_sound_dna.as_deref(),
            Some(songkit.as_str())
        );
        let doc = ui.studio.doc.as_ref().unwrap();
        assert!(doc.project.tracks.values().any(|track| {
            track
                .instrument
                .as_ref()
                .unwrap()
                .corners
                .contains(&songkit)
        }));
        play_some(&doc.project, &dir.0, 0.);

        dir.save_take(&mut ui, &mut worker, VoiceTarget::PaintCanvas);
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.paint.canvas().is_none() && Instant::now() < deadline {
            ui.studio.paint_tick(&ui.ctx);
            thread::sleep(Duration::from_millis(5));
        }
        let canvas = ui
            .studio
            .paint
            .canvas()
            .expect("recorded spectrogram is ready");
        let col = canvas.cols() / 2;
        assert!((0..canvas.rows()).any(|row| canvas.cell(col, row).unwrap().energy > 1e-3));
    }

    #[test]
    fn short_quiet_take_is_trimmed_and_keeps_its_pitch() {
        let mut capture = hum();
        capture.frames.fill([0.; 2]);
        let start = RATE as usize / 5;
        for (i, sample) in capture.frames[start..start + 1400].iter_mut().enumerate() {
            *sample = [0.000_12 * (std::f32::consts::TAU * 440. * i as f32 / RATE as f32).sin(); 2];
        }
        let take = VoiceTake::trim(capture).unwrap();
        assert!(take.seconds() >= 0.03 && take.seconds() < 0.1);
        assert!(take.frames.iter().any(|frame| frame[0] > 0.000_11));
        assert!(
            cadence::analyse_melody(&take.playback().unwrap(), 120.)
                .iter()
                .any(|note| note.pitch == 69)
        );
    }

    #[test]
    fn silence_and_capture_error_leave_the_document_untouched_and_mic_reusable() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        let mut silent = hum();
        silent.frames.fill([0.; 2]);
        send_take(&mut ui, silent);
        assert_eq!(ui.studio.status, NO_SOUND);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(!ui.studio.voice_mic.busy());

        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        ui.audio_events
            .send(AudioEvent::CaptureFailed(NO_MIC.into()))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(ui.studio.status, NO_MIC);
        assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &doc));
        assert!(!ui.studio.voice_mic.busy());
        assert!(ui.commands.try_recv().is_err());

        ui.studio.start_voice_mic(VoiceTarget::Sounds);
        assert!(ui.studio.voice_mic.active.is_some());
    }
}
