use crate::project_io::Document;
use eframe::egui::Context;
use nada_core::{
    Assets, Engine, Frame, Project, SAMPLE_RATE,
    rigs::{SoundCraftSpec, build_crafted_track},
};
use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

pub(crate) const SKETCH_SECONDS: u32 = 4;
pub(crate) type SketchJob = Receiver<Result<Arc<[Frame]>, String>>;

pub(crate) fn sketch_beats(project: &Project) -> f64 {
    f64::from(SKETCH_SECONDS) * project.tempo_bpm / 60.
}

pub(crate) fn preview_project(source: &Project, spec: &SoundCraftSpec) -> Project {
    let mut project = Project {
        tempo_bpm: source.tempo_bpm,
        key: source.key_at(0.).into(),
        time_signature: source.time_signature,
        sounds: source.sounds.clone(),
        ..Project::default()
    };
    build_crafted_track(&mut project, spec);
    project
}

pub(crate) fn render_sketch(engine: Engine) -> Arc<[Frame]> {
    render_sketch_from(engine, 0.)
}

pub(crate) fn render_sketch_from(mut engine: Engine, start_beat: f64) -> Arc<[Frame]> {
    let start_frame = engine.frames_at(start_beat);
    // Warm up delay and reverb for one second without rendering a long silent lead-in.
    let warmup = u64::from(SAMPLE_RATE);
    if start_frame > warmup {
        engine.seek_offline(start_frame - warmup);
    }
    let mut scratch = [[0.; 2]; 512];
    while engine.position() < start_frame {
        let count = (start_frame - engine.position()).min(scratch.len() as u64) as usize;
        engine.render(&mut scratch[..count]);
    }
    render_preview(engine, (SKETCH_SECONDS * SAMPLE_RATE) as usize)
}

fn render_preview(mut engine: Engine, len: usize) -> Arc<[Frame]> {
    let mut frames = vec![[0.; 2]; len];
    engine.render(&mut frames);
    // End cleanly when a long phrase crosses the four-second listening window.
    let lead = (SAMPLE_RATE / 200) as usize;
    for (index, frame) in frames[..lead].iter_mut().enumerate() {
        *frame = frame.map(|sample| sample * index as f32 / lead as f32);
    }
    let edge = (SAMPLE_RATE / 20) as usize;
    for (index, frame) in frames[len - edge..].iter_mut().rev().enumerate() {
        *frame = frame.map(|sample| sample * index as f32 / edge as f32);
    }
    frames.into()
}

pub(crate) fn sketch(ctx: &Context, base: Option<Arc<Document>>, project: Project) -> SketchJob {
    sketch_from(ctx, base, project, 0.)
}

pub(crate) fn sketch_from(
    ctx: &Context,
    base: Option<Arc<Document>>,
    project: Project,
    start_beat: f64,
) -> SketchJob {
    audition_render_from(
        ctx,
        base.map(|doc| doc.assets.clone()),
        project,
        false,
        start_beat,
    )
}

pub(crate) fn sketch_pair(
    ctx: &Context,
    base: Option<Arc<Document>>,
    before: Project,
    after: Project,
) -> SketchJob {
    render_job(ctx, move || {
        let media = base.as_ref().map(|doc| &doc.assets);
        let before = render_sketch(preview_engine(media, &before)?);
        let after = render_sketch(preview_engine(media, &after)?);
        Ok([before.as_ref(), after.as_ref()].concat().into())
    })
}

pub(crate) fn audition_render(
    ctx: &Context,
    media: Option<Assets>,
    project: Project,
    single_note: bool,
) -> SketchJob {
    audition_render_from(ctx, media, project, single_note, 0.)
}

fn audition_render_from(
    ctx: &Context,
    media: Option<Assets>,
    project: Project,
    single_note: bool,
    start_beat: f64,
) -> SketchJob {
    render_job(ctx, move || {
        let engine = preview_engine(media.as_ref(), &project)?;
        Ok(if single_note {
            render_preview(engine, (SAMPLE_RATE * 5 / 4) as usize)
        } else {
            render_sketch_from(engine, start_beat)
        })
    })
}

fn preview_engine(media: Option<&Assets>, project: &Project) -> Result<Engine, String> {
    match media {
        Some(assets) => Engine::with_assets(project, assets, None),
        None => Engine::prepare(project, Path::new("."), None),
    }
}

fn render_job(
    ctx: &Context,
    render: impl FnOnce() -> Result<Arc<[Frame]>, String> + Send + 'static,
) -> SketchJob {
    let (send, recv) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = send.send(render());
        ctx.request_repaint();
    });
    recv
}
