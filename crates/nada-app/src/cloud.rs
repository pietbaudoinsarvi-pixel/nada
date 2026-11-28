use eframe::egui::Context;
use nada_agent::{AskOptions, Conversation, Event, Outcome, ProjectSound, SoundRequest};
use nada_gen::{GeneratedSound, GenerationRequest};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::AtomicBool,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

pub enum Reply {
    Stream(Event),
    Done(Result<(Conversation, Outcome), String>),
}

pub fn ask(
    ctx: Context,
    dir: PathBuf,
    mut conversation: Conversation,
    prompt: String,
    settings: crate::panels::Preferences,
    cancel: Arc<AtomicBool>,
) -> Receiver<Reply> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let fake = std::env::var("NADA_FAKE_AI").ok();
        let endpoint = fake.as_ref().map(|root| format!("{root}/v1/messages"));
        let result = conversation.ask_with(
            &dir,
            &prompt,
            AskOptions {
                model: (!settings.model.is_empty()).then_some(settings.model.as_str()),
                effort: (!settings.effort.is_empty()).then_some(settings.effort.as_str()),
                cancel: Some(&cancel),
                fake_endpoint: endpoint.as_deref(),
            },
            generate,
            |event| {
                let _ = send.send(Reply::Stream(event));
                ctx.request_repaint();
            },
        );
        let _ = send.send(Reply::Done(result.map(|outcome| (conversation, outcome))));
        ctx.request_repaint();
    });
    recv
}

pub fn sound(
    ctx: Context,
    dir: PathBuf,
    request: SoundRequest,
    fit_tempo: bool,
    fit_key: bool,
    effective_key: Option<String>,
) -> Receiver<Result<Vec<ProjectSound>, String>> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let result = nada_agent::sound_with(&dir, request, |input| {
            let mut input = input.clone();
            if !fit_tempo {
                input.hints.bpm = None;
                input.beats_per_bar = None;
            }
            input.hints.key = if fit_key {
                effective_key
                    .as_deref()
                    .and_then(analysis_key)
                    .and_then(|key| key.parse().ok())
                    .or(input.hints.key)
            } else {
                None
            };
            let mut sounds = generate(&input)?;
            if fit_key
                && let Some(key) = effective_key.as_deref()
                && let Err(error) = sounds
                    .iter_mut()
                    .try_for_each(|sound| fit_to_scale(sound, key, input.hints))
            {
                for sound in &sounds {
                    let _ = std::fs::remove_file(&sound.path);
                }
                return Err(error);
            }
            Ok(sounds)
        });
        let _ = send.send(result);
        ctx.request_repaint();
    });
    recv
}

fn generate(input: &GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>> {
    if let Ok(root) = std::env::var("NADA_FAKE_AI") {
        if !root
            .strip_prefix("http://127.0.0.1:")
            .is_some_and(|port| port.parse::<u16>().is_ok())
        {
            return Err("The fake sound endpoint must be on 127.0.0.1.".into());
        }
        return nada_gen::generate_at(
            input,
            &format!("{root}/v2beta"),
            &root,
            Duration::from_millis(10),
            |_| Ok(Some("nada-test-key".into())),
        );
    }
    nada_gen::generate(input)
}

pub fn keys() -> [bool; 3] {
    if std::env::var_os("NADA_FAKE_AI").is_some() {
        return [true; 3];
    }
    [
        "ANTHROPIC_API_KEY",
        "STABILITY_API_KEY",
        "ELEVENLABS_API_KEY",
    ]
    .map(|name| nada_gen::api_key(name).is_ok_and(|value| value.is_some()))
}

fn analysis_key(text: &str) -> Option<String> {
    if let Ok(key) = text.parse::<nada_gen::Key>() {
        return Some(key.to_string());
    }
    let (tonic, notes) = crate::model::pitch_scale(text)?;
    // Generation analyses major and minor. Use the relative major for other modes.
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let major = [0, 2, 4, 5, 7, 9, 11];
    let relative = (0..12).find(|offset| {
        notes
            .iter()
            .all(|note| major.contains(&((note + 12 - offset) % 12)))
    })?;
    Some(format!(
        "{} major",
        NAMES[((tonic + relative) % 12) as usize]
    ))
}

fn fit_to_scale(
    sound: &mut GeneratedSound,
    key: &str,
    hints: nada_gen::AnalysisHints,
) -> nada_gen::Result<()> {
    let Some((tonic, scale)) = crate::model::pitch_scale(key) else {
        return Ok(());
    };
    let mut shift = 0.;
    if let Some(root) = sound.analysis.root_note {
        let relative = (root.midi + 12 - tonic) % 12;
        let closest = [-1i16, 1, -2, 2]
            .into_iter()
            .find(|step| scale.contains(&((i16::from(relative) + step).rem_euclid(12) as u8)));
        let semitones = if scale.contains(&relative) {
            0
        } else {
            closest.unwrap_or(0)
        };
        shift = f64::from(semitones) - root.cents_from_midi / 100.;
    } else if let (Ok(target), Some(detected)) =
        (key.parse::<nada_gen::Key>(), sound.analysis.keys.first())
        && target.is_minor() == detected.key.is_minor()
        && detected.score >= 0.6
    {
        let distance = i16::from(target.tonic()) - i16::from(detected.key.tonic());
        shift = f64::from((distance + 6).rem_euclid(12) - 6);
    }
    if shift.abs() < 0.05 {
        return Ok(());
    }
    let audio = nada_gen::Audio::read(&sound.path)?;
    let fitted = nada_gen::stretch_and_shift(&audio, 1., shift)?;
    let peak = fitted
        .frames()
        .iter()
        .flatten()
        .map(|x| x.abs())
        .fold(0_f32, f32::max);
    let fitted = if peak > 0.95 {
        let gain = 0.95 / peak;
        sound.processing.gain_db += f64::from(20. * gain.log10());
        nada_gen::Audio::from_stereo(
            fitted
                .frames()
                .iter()
                .map(|frame| frame.map(|x| x * gain))
                .collect(),
        )?
    } else {
        fitted
    };
    let temp = sound.path.with_extension("fitted.wav");
    fitted.save_wav(&temp)?;
    if let Err(error) = std::fs::rename(&temp, &sound.path) {
        let _ = std::fs::remove_file(temp);
        return Err(error.into());
    }
    sound.analysis = nada_gen::analyse(&fitted, hints);
    sound.processing.pitch_shift_cents += shift * 100.;
    Ok(())
}
