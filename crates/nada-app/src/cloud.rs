use eframe::egui::Context;
use nada_agent::{AskOptions, Conversation, Direction, Outcome, Update};
use nada_gen::{
    GeneratedSound, GenerationOutcome, GenerationProgress, GenerationRequest, ProviderEndpoints,
};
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
    Stream(Update),
    Done(Result<(Conversation, Outcome), String>),
}

pub fn ask(
    ctx: Context,
    dir: PathBuf,
    mut conversation: Conversation,
    prompt: String,
    settings: crate::preferences::Preferences,
    direction: Direction,
    cancel: Arc<AtomicBool>,
) -> Receiver<Reply> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let fake = std::env::var("NADA_FAKE_AI").ok();
        let endpoint = fake.as_ref().map(|root| format!("{root}/v1/messages"));
        let result = conversation.ask_directed(
            &dir,
            &prompt,
            AskOptions {
                model: (!settings.model.is_empty()).then_some(settings.model.as_str()),
                effort: (!settings.effort.is_empty()).then_some(settings.effort.as_str()),
                cancel: Some(&cancel),
                fake_endpoint: endpoint.as_deref(),
            },
            &direction,
            generate,
            |update| {
                let _ = send.send(Reply::Stream(update));
                ctx.request_repaint();
            },
        );
        if result.is_ok() {
            let _ = conversation.save(&dir);
        }
        let _ = send.send(Reply::Done(result.map(|outcome| (conversation, outcome))));
        ctx.request_repaint();
    });
    recv
}

pub enum Staging {
    Progress(GenerationProgress),
    Done(Result<GenerationOutcome, String>),
}

/// Generate takes into `staging` for audition. Nothing touches the project until a take is kept.
pub fn stage(
    ctx: Context,
    request: GenerationRequest,
    staging: PathBuf,
    cancel: Arc<AtomicBool>,
) -> Receiver<Staging> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let report = |p: GenerationProgress| {
            let _ = send.send(Staging::Progress(p));
            ctx.request_repaint();
        };
        let result = std::fs::create_dir_all(&staging)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                if let Ok(root) = std::env::var("NADA_FAKE_AI") {
                    let mut staged = request.clone();
                    staged.output_dir = staging.clone();
                    let stability = format!("{}/v2beta", fake_root(&root)?);
                    nada_gen::generate_with_endpoints(
                        &staged,
                        ProviderEndpoints {
                            stability: &stability,
                            elevenlabs: &root,
                            ..ProviderEndpoints::default()
                        },
                        Duration::from_millis(10),
                        Some(&cancel),
                        |_| Ok(Some("nada-test-key".into())),
                        report,
                    )
                    .map_err(|e| e.to_string())
                } else {
                    nada_gen::generate_to_dir(&request, None, &staging, Some(&cancel), report)
                        .map_err(|e| e.to_string())
                }
            });
        let _ = send.send(Staging::Done(result));
        ctx.request_repaint();
    });
    recv
}

fn fake_root(root: &str) -> Result<&str, String> {
    root.strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| port.parse::<u16>().is_ok())
        .then_some(root)
        .ok_or_else(|| "The fake sound endpoint must be on 127.0.0.1.".into())
}

/// The assistant's own sound tool, which writes straight into its draft.
fn generate(input: &GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>> {
    if let Ok(root) = std::env::var("NADA_FAKE_AI") {
        let root = fake_root(&root)?;
        return nada_gen::generate_at(
            input,
            &format!("{root}/v2beta"),
            root,
            Duration::from_millis(10),
            |_| Ok(Some("nada-test-key".into())),
        );
    }
    nada_gen::generate(input)
}

/// Major and minor keys for analysis hints. Other modes use their relative major.
pub fn analysis_key(text: &str) -> Option<String> {
    if let Ok(key) = text.parse::<nada_gen::Key>() {
        return Some(key.to_string());
    }
    let (tonic, notes) = crate::model::pitch_scale(text)?;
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

/// Ask for language and musical direction from a temporary, isolated sketch.
pub(crate) fn start_advice(
    ctx: Context,
    project: nada_core::Project,
    prompt: String,
    provider: nada_agent::Provider,
    settings: crate::preferences::Preferences,
    cancel: Arc<AtomicBool>,
) -> Receiver<Result<String, String>> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let reply = (|| {
            let dir = nada_core::export::create_exclusive_staging_dir(
                &std::env::temp_dir(),
                "nada-start",
            )?;
            let result = (|| {
                std::fs::write(dir.join(nada_core::PROJECT_FILE), project.to_text()?)
                    .map_err(|e| e.to_string())?;
                let fake = std::env::var("NADA_FAKE_AI")
                    .ok()
                    .map(|root| format!("{root}/v1/messages"));
                let outcome = Conversation::default().ask_directed(
                    &dir,
                    &prompt,
                    AskOptions {
                        model: (!settings.model.is_empty()).then_some(settings.model.as_str()),
                        effort: (!settings.effort.is_empty()).then_some(settings.effort.as_str()),
                        cancel: Some(&cancel),
                        fake_endpoint: fake.as_deref(),
                    },
                    &Direction {
                        provider,
                        preview_only: true,
                        ..Direction::default()
                    },
                    |_| Err("The Start margin only asks for words and musical direction.".into()),
                    |_| {},
                )?;
                if let Some(draft) = outcome.pending {
                    draft.discard();
                }
                Ok(outcome.answer)
            })();
            let _ = std::fs::remove_dir_all(&dir);
            result
        })();
        let _ = send.send(reply);
        ctx.request_repaint();
    });
    recv
}
