use eframe::egui::Context;
use nada_agent::{AskOptions, Conversation, Direction, Outcome, Update};
use nada_gen::{
    GeneratedSound, GenerationOutcome, GenerationProgress, GenerationRequest, ProviderEndpoints,
};
use std::{
    path::{Path, PathBuf},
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
    Done(Result<Completed, String>),
}

/// Owns a proposed draft until the UI accepts delivery. A cancelled or superseded
/// job can leave a completion in the channel, and its generated files need cleanup.
pub(crate) struct Completed(Option<(Conversation, Outcome)>);

impl Completed {
    pub(crate) fn new(conversation: Conversation, outcome: Outcome) -> Self {
        Self(Some((conversation, outcome)))
    }

    pub(crate) fn take(mut self) -> (Conversation, Outcome) {
        self.0.take().unwrap()
    }
}

impl Drop for Completed {
    fn drop(&mut self) {
        if let Some((_, outcome)) = &self.0
            && let Some(draft) = &outcome.pending
        {
            draft.discard();
        }
    }
}

pub(crate) enum AskProject {
    Open(PathBuf),
    Sketch(Box<nada_core::Project>),
}

pub(crate) struct Request {
    pub project: AskProject,
    pub conversation: Conversation,
    pub prompt: String,
    pub model: String,
    pub effort: String,
    pub fake_endpoint: Option<String>,
    pub direction: Direction,
    pub cancel: Arc<AtomicBool>,
}

pub(crate) fn ask(ctx: Context, request: Request) -> Receiver<Reply> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let Request {
            project,
            mut conversation,
            prompt,
            model,
            effort,
            fake_endpoint,
            direction,
            cancel,
        } = request;
        let ask = |conversation: &mut Conversation, dir: &std::path::Path, temporary| {
            conversation.ask_directed(
                dir,
                &prompt,
                AskOptions {
                    model: (!model.is_empty()).then_some(model.as_str()),
                    effort: (!effort.is_empty()).then_some(effort.as_str()),
                    cancel: Some(&cancel),
                    fake_endpoint: fake_endpoint.as_deref(),
                },
                &direction,
                |request| {
                    if temporary {
                        Err("Open eerst een project om geluid te maken.".into())
                    } else {
                        generate(request)
                    }
                },
                |update| {
                    let _ = send.send(Reply::Stream(update));
                    ctx.request_repaint();
                },
            )
        };
        let result = match project {
            AskProject::Open(dir) => ask(&mut conversation, &dir, false),
            AskProject::Sketch(project) => {
                ask_sketch(&project, |dir| ask(&mut conversation, dir, true))
            }
        };
        let _ = send.send(Reply::Done(
            result.map(|outcome| Completed::new(conversation, outcome)),
        ));
        ctx.request_repaint();
    });
    recv
}

fn ask_sketch(
    project: &nada_core::Project,
    ask: impl FnOnce(&Path) -> Result<Outcome, String>,
) -> Result<Outcome, String> {
    let text = project.to_text()?;
    let dir = nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-start")?;
    let result = std::fs::write(dir.join(nada_core::PROJECT_FILE), text)
        .map_err(|error| error.to_string())
        .and_then(|()| ask(&dir));
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
#[test]
fn sketch_worker_keeps_the_pending_draft_after_removing_the_scratch_project() {
    use nada_agent::{PendingChange, ProjectDiff};
    use nada_core::{PROJECT_FILE, Project};
    let original = Project::default();
    let proposed = Project {
        tempo_bpm: 104.,
        ..original.clone()
    };
    let outcome = ask_sketch(&original, |dir| {
        let original_text = std::fs::read_to_string(dir.join(PROJECT_FILE)).unwrap();
        assert_eq!(Project::parse(&original_text).unwrap(), original);
        let proposed_text = proposed.to_text()?;
        Ok(Outcome {
            answer: "Voorstel".into(),
            committed: false,
            pending: Some(Box::new(PendingChange {
                dir: dir.into(),
                diff: ProjectDiff::between(&original_text, &proposed_text),
                original_text,
                proposed_text,
                generated_files: vec![],
                wrote_full_project: true,
            })),
            usage: Default::default(),
            studio_actions: vec![],
        })
    })
    .unwrap();
    let draft = outcome.pending.unwrap();
    assert!(!draft.dir.exists());
    assert_eq!(Project::parse(&draft.proposed_text).unwrap(), proposed);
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
