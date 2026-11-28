#[path = "../../nada-gen/src/test_http.rs"]
mod http;

use super::*;
use crate::messages::DEFAULT_MODEL;
use http::{Reply, Request, serve};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

struct ProjectDir(PathBuf);

impl ProjectDir {
    fn new() -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nada-agent-test-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        nada_core::new_project(&dir).unwrap();
        Self(dir)
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.join(nada_core::PROJECT_FILE)).unwrap()
    }

    fn revisions(&self) -> usize {
        fs::read_dir(self.0.join(".nada"))
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry.file_name().to_str().is_some_and(|name| {
                    name.len() == 17
                        && name.ends_with(".toml")
                        && name[..12].bytes().all(|byte| byte.is_ascii_digit())
                })
            })
            .count()
    }
}

impl Drop for ProjectDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const KEY: &str = "fake-key-must-not-appear";
const PROMPT: &str = "Make this four beats faster";
const REPLACEMENT: &str = "tempo_bpm=124 # keep this exact\r\n";

fn api(url: String) -> Messages {
    Messages {
        provider: AssistantProvider::Anthropic,
        url: format!("{url}/v1/messages"),
        key: KEY.into(),
        model: DEFAULT_MODEL.into(),
        effort: "medium".into(),
    }
}

fn start() -> Value {
    json!({"type":"message_start","message":{
        "id":"msg_fake","role":"assistant","type":"message","model":DEFAULT_MODEL,"content":[],
        "usage":{"input_tokens":12,"output_tokens":1,"cache_creation_input_tokens":3200,"cache_read_input_tokens":0},
    }})
}

fn stop(reason: &str) -> [Value; 2] {
    [
        json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":40}}),
        json!({"type":"message_stop"}),
    ]
}

fn sse(events: impl IntoIterator<Item = Value>) -> Reply {
    let mut body = String::from(": a comment\r\n\r\n");
    for event in events {
        body += &format!(
            "event: {}\r\ndata: {event}\r\n\r\n",
            event["type"].as_str().unwrap()
        );
    }
    chunked(body)
}

/// Split inside the event fields as well as between them, over chunked HTTP.
fn chunked(body: String) -> Reply {
    let mut encoded = Vec::new();
    for part in body.as_bytes().chunks(17) {
        use std::io::Write;
        write!(&mut encoded, "{:x}\r\n", part.len()).unwrap();
        encoded.extend_from_slice(part);
        encoded.extend_from_slice(b"\r\n");
    }
    encoded.extend_from_slice(b"0\r\n\r\n");
    Reply::new(200, encoded)
        .header("Content-Type", "text/event-stream")
        .header("Transfer-Encoding", "chunked")
}

fn block(index: usize, content: Value) -> Value {
    json!({"type":"content_block_start","index":index,"content_block":content})
}

fn delta(index: usize, delta: Value) -> Value {
    json!({"type":"content_block_delta","index":index,"delta":delta})
}

fn end_block(index: usize) -> Value {
    json!({"type":"content_block_stop","index":index})
}

fn text_answer(text: &str) -> Reply {
    sse([
        start(),
        block(0, json!({"type":"text","text":""})),
        delta(0, json!({"type":"text_delta","text":text})),
        end_block(0),
    ]
    .into_iter()
    .chain(stop("end_turn")))
}

fn tool(index: usize, name: &str, input: &str) -> Vec<Value> {
    let mut events = vec![block(
        index,
        json!({"type":"tool_use","name":name,"id":format!("tool_{index}"),"input":{}}),
    )];
    let mut start = 0;
    for (i, _) in input.char_indices().skip(1).step_by(3) {
        events.push(delta(
            index,
            json!({"type":"input_json_delta","partial_json":&input[start..i]}),
        ));
        start = i;
    }
    events.extend([
        delta(
            index,
            json!({"type":"input_json_delta","partial_json":&input[start..]}),
        ),
        end_block(index),
    ]);
    events
}

fn tools(calls: &[(&str, &str)]) -> Reply {
    sse(std::iter::once(start())
        .chain(
            calls
                .iter()
                .enumerate()
                .flat_map(|(i, (name, input))| tool(i, name, input)),
        )
        .chain(stop("tool_use")))
}

fn write_input() -> String {
    json!({"text":REPLACEMENT}).to_string()
}

fn body(request: &Request) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

fn run_plain(api: &Messages, dir: &ProjectDir) -> Result<Outcome> {
    Conversation::default().run(
        &dir.0,
        PROMPT,
        api,
        |_| panic!("Unexpected sound generation"),
        |_| (),
    )
}

#[test]
fn plain_answer_checks_entire_request_and_keeps_context_for_follow_up() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let (url, server) = serve(vec![
        text_answer("Nothing changed."),
        text_answer("Still nothing."),
    ]);
    let mut events = Vec::new();
    let mut conversation = Conversation::default();
    let api = api(url);
    let result = conversation
        .run(
            &dir.0,
            PROMPT,
            &api,
            |_| unreachable!(),
            |event| events.push(event),
        )
        .unwrap();
    assert_eq!(result.answer, "Nothing changed.");
    assert!(!result.committed);
    assert!((result.usage.cost_usd.unwrap() - 0.016848).abs() < 1e-9);
    assert!(
        matches!(&events[..], [Event::Text(text), Event::Final(answer), Event::Usage(_)] if text == answer)
    );
    conversation
        .run(&dir.0, "A bit less", &api, |_| unreachable!(), |_| ())
        .unwrap();
    assert_eq!(dir.revisions(), 1);
    assert_eq!(dir.text(), original);
    let requests = server.join().unwrap();
    let first = &requests[0];
    assert_eq!(first.line, "POST /v1/messages HTTP/1.1");
    assert_eq!(first.headers["x-api-key"], KEY);
    assert_eq!(first.headers["anthropic-version"], "2026-10-21");
    assert_eq!(
        first.headers["anthropic-beta"],
        "server-side-fallback-2026-07-01"
    );
    assert_eq!(first.headers["content-type"], "application/json");
    assert_eq!(first.headers["accept"], "text/event-stream");
    let first = body(first);
    assert_eq!(
        first,
        json!({
            "model":DEFAULT_MODEL, "max_tokens":64000, "stream":true,
            "thinking":{"type":"adaptive","display":"summarized"},
            "output_config":{"effort":"medium"}, "fallbacks":"default",
            "system":[
                {"type":"text","text":include_str!("../assistant.md")},
                {"type":"text","text":nada_core::describe(),"cache_control":{"type":"ephemeral"}}
            ],
            "tools": crate::tools::definitions(),
            "messages":[{"role":"user","content":[
                {"type":"text","text":format!("Current project.toml:\n{original}")},
                {"type":"text","text":PROMPT}
            ]}],
        })
    );
    let tools = first["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    for (tool, (name, required)) in tools.iter().zip([
        ("read_project", json!([])),
        ("write_project", json!(["text"])),
        ("edit_project", json!(["replacements"])),
        ("make_sound", json!(["mode", "name", "prompt"])),
        ("measure", json!([])),
    ]) {
        assert_eq!(tool["name"], name);
        assert!(tool["description"].is_string());
        assert_eq!(tool["eager_input_streaming"], true);
        assert_eq!(tool["input_schema"]["type"], "object");
        assert_eq!(tool["input_schema"]["additionalProperties"], false);
        assert_eq!(tool["input_schema"]["required"], required);
    }
    let second = body(&requests[1]);
    assert_eq!(first["system"], second["system"]);
    // The earlier snapshot is condensed, and the rolling cache breakpoint sits on that turn.
    assert_eq!(
        second["messages"][0],
        json!({"role":"user","content":[
            {"type":"text","text":"[earlier project.toml snapshot omitted]"},
            {"type":"text","text":PROMPT,"cache_control":{"type":"ephemeral"}}
        ]})
    );
    assert_eq!(
        second["messages"][1],
        json!({"role":"assistant","content":[{"type":"text","text":"Nothing changed."}]})
    );
    assert_eq!(second["messages"][2]["content"][1]["text"], "A bit less");
}

#[test]
fn fragmented_write_and_read_share_one_result_message_and_one_revision() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let initial = vec![
        start(),
        json!({"type":"ping"}),
        block(0, json!({"type":"thinking","thinking":"","signature":""})),
        delta(
            0,
            json!({"type":"thinking_delta","thinking":"A small tempo change."}),
        ),
        delta(0, json!({"type":"signature_delta","signature":"a"})),
        delta(0, json!({"type":"signature_delta","signature":"bc"})),
        end_block(0),
        block(1, json!({"type":"redacted_thinking","data":"opaque"})),
        end_block(1),
    ];
    let first = sse(initial
        .into_iter()
        .chain(tool(2, "write_project", &write_input()))
        .chain(tool(3, "read_project", "{}"))
        .chain(stop("tool_use")));
    let (url, server) = serve(vec![first, text_answer("Faster.")]);
    let result = run_plain(&api(url), &dir).unwrap();
    assert!(result.committed);
    assert_eq!(dir.revisions(), 2);
    assert_eq!(dir.text(), REPLACEMENT);
    nada_core::undo(&dir.0).unwrap();
    assert_eq!(dir.text(), original);
    let requests = server.join().unwrap();
    let second = body(&requests[1]);
    assert_eq!(
        second["messages"][1],
        json!({"role":"assistant","content":[
            {"type":"thinking","thinking":"A small tempo change.","signature":"abc"},
            {"type":"redacted_thinking","data":"opaque"},
            {"type":"tool_use","name":"write_project","id":"tool_2","input":{"text":REPLACEMENT}},
            {"type":"tool_use","name":"read_project","id":"tool_3","input":{}}
        ]})
    );
    assert_eq!(
        second["messages"][2],
        json!({"role":"user","content":[
            {"type":"tool_result","tool_use_id":"tool_2","content":"Project draft validated."},
            {"type":"tool_result","tool_use_id":"tool_3","content":REPLACEMENT}
        ]})
    );
}

#[test]
fn validation_and_eager_input_errors_return_problems_and_the_model_can_repair() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let invalid = json!({"text":"unknown=99\ntempo_bpm=-5"}).to_string();
    let first = tools(&[
        ("write_project", &invalid),
        ("read_project", "{}"),
        ("write_project", "{\"text\":"),
        ("write_project", r#"{"text":"tempo_bpm=90","extra":true}"#),
    ]);
    let second = tools(&[("write_project", &write_input())]);
    let (url, server) = serve(vec![first, second, text_answer("Fixed.")]);
    run_plain(&api(url), &dir).unwrap();
    assert_eq!(dir.text(), REPLACEMENT);
    let requests = server.join().unwrap();
    let replay = body(&requests[1]);
    let replies = replay["messages"][2]["content"].as_array().unwrap();
    assert_eq!(replies[0]["is_error"], true);
    let problems = replies[0]["content"].as_str().unwrap();
    assert!(problems.contains("unknown") && problems.contains("tempo_bpm"));
    assert_eq!(replies[1]["content"], original);
    assert_eq!(replies[2]["is_error"], true);
    assert!(replies[2]["content"].as_str().unwrap().contains("JSON"));
    assert_eq!(replay["messages"][1]["content"][2]["input"], json!({}));
    assert_eq!(replies[3]["is_error"], true);
    assert!(replies[3]["content"].as_str().unwrap().contains("extra"));
}

#[test]
fn edits_are_exact_ordered_and_atomic_and_measure_uses_the_draft() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let song = "tempo_bpm=120\norder=['key']\n[tracks.key.instrument]\nkind='synth'\n[[tracks.key.clips]]\nkind='notes'\nstart_beats=1\nlength_beats=1\nnotes='0 C3 1 0.8'\n";
    let write = json!({"text":song}).to_string();
    let broken = json!({"replacements":[{"old":"C3","new":"D4"},{"old":"absent","new":"ignored"}]})
        .to_string();
    let good =
        json!({"replacements":[{"old":"C3","new":"D4"},{"old":"D4","new":"D5"}]}).to_string();
    let (url, server) = serve(vec![
        tools(&[
            ("write_project", &write),
            ("edit_project", &broken),
            ("read_project", "{}"),
            ("edit_project", &good),
            ("measure", r#"{"track":"key","start":1,"end":2}"#),
        ]),
        text_answer("An octave higher."),
    ]);
    assert!(run_plain(&api(url), &dir).unwrap().committed);
    assert!(dir.text().contains("D5"));
    assert_eq!(dir.revisions(), 2);
    let requests = server.join().unwrap();
    let second = body(&requests[1]);
    let results = second["messages"][2]["content"].as_array().unwrap();
    assert_eq!(results[1]["is_error"], true);
    assert_eq!(results[2]["content"], song);
    let meter = results[4]["content"].as_str().unwrap();
    assert!(meter.contains("frames 24000 to 48000"));
    assert!(!meter.contains("-inf"));
    nada_core::undo(&dir.0).unwrap();
    assert_eq!(dir.text(), original);
}

#[test]
fn refusal_token_limit_and_interrupted_stream_roll_back_earlier_tools() {
    for (reply, error) in [
        (
            sse(std::iter::once(start()).chain(stop("refusal"))),
            "declined",
        ),
        (
            sse(std::iter::once(start())
                .chain(tool(0, "write_project", &write_input()))
                .chain(stop("max_tokens"))),
            "output tokens",
        ),
        (
            sse([
                start(),
                json!({"type":"error","error":{"message":format!("The link went down ({KEY})")}}),
            ]),
            "interrupted",
        ),
        (sse([start()]), "before the final event"),
    ] {
        let dir = ProjectDir::new();
        let original = dir.text();
        let (url, server) = serve(vec![tools(&[("write_project", &write_input())]), reply]);
        let result = run_plain(&api(url), &dir).err().unwrap();
        assert!(result.contains(error), "{result}");
        assert!(!result.contains(KEY));
        assert_eq!(dir.text(), original);
        assert_eq!(dir.revisions(), 1);
        server.join().unwrap();
    }
}

#[test]
fn rate_limit_and_overload_retry_with_the_same_body() {
    let dir = ProjectDir::new();
    let (url, server) = serve(vec![
        Reply::new(429, "{}").header("Retry-After", "0"),
        Reply::new(529, "{}").header("Retry-After", "Sat, 01 Jan 2000 00:00:00 GMT"),
        text_answer("Back."),
    ]);
    assert_eq!(run_plain(&api(url), &dir).unwrap().answer, "Back.");
    let requests = server.join().unwrap();
    assert!(requests.windows(2).all(|pair| pair[0].body == pair[1].body));
}

#[test]
fn authentication_and_bad_request_errors_are_safe_and_readable() {
    let dir = ProjectDir::new();
    for (status, expected) in [(401, "rejected the API key"), (400, "request parameters")] {
        let (url, server) =
            serve(vec![Reply::new(status, json!({
            "type":"error","error":{"message":format!("Invalid request parameters ({KEY})")},
        }).to_string())]);
        let error = run_plain(&api(url), &dir).err().unwrap();
        assert!(error.contains(expected) && !error.contains(KEY), "{error}");
        server.join().unwrap();
    }
}

#[test]
fn an_external_edit_is_preserved() {
    let dir = ProjectDir::new();
    let (url, server) = serve(vec![
        tools(&[("write_project", &write_input())]),
        text_answer("Done."),
    ]);
    let outside = "tempo_bpm=136 # external edit\n";
    let result = Conversation::default().run(
        &dir.0,
        PROMPT,
        &api(url),
        |_| unreachable!(),
        |event| {
            if matches!(event, Event::ToolFinished(_)) {
                nada_core::commit(&dir.0, outside).unwrap();
            }
        },
    );
    assert!(result.err().unwrap().contains("changed since"));
    assert_eq!(dir.text(), outside);
    assert_eq!(dir.revisions(), 2);
    server.join().unwrap();
}

#[test]
fn make_sound_runs_the_provider_and_registers_the_saved_wav() {
    let dir = ProjectDir::new();
    // Inline tables are valid inputs to the core and already occur in hand-written projects.
    nada_core::commit(
        &dir.0,
        "tempo_bpm=120\nkey='D Dorian'\nsounds = {} # my empty sounds\n",
    )
    .unwrap();
    let original = dir.text();
    let dir_path = &dir.0;
    let audio = nada_gen::Audio::from_stereo(
        (0..96_000)
            .map(|i| [1.1 * (std::f32::consts::TAU * 146.832 * i as f32 / 48_000.0).sin(); 2])
            .collect(),
    )
    .unwrap();
    let (provider_url, provider) = serve(vec![
        http::started(),
        Reply::new(200, audio.to_wav().unwrap()).header("seed", "177"),
    ]);
    let (url, messages) = serve(vec![
        tools(&[
            (
                "make_sound",
                r#"{"mode":"text","name":"dark drone","prompt":"D drone","seconds":2,"loop":true,"provider":"stability","seed":177}"#,
            ),
            ("read_project", "{}"),
        ]),
        text_answer("The drone is ready."),
    ]);
    let outcome = Conversation::default()
        .run(
            dir_path,
            PROMPT,
            &api(url),
            |request| {
                assert_eq!(request.hints.bpm, Some(120.));
                assert_eq!(request.hints.key.unwrap().to_string(), "D Dorian");
                nada_gen::generate_at(request, &provider_url, "", Duration::ZERO, |_| {
                    Ok(Some(KEY.into()))
                })
            },
            |_| (),
        )
        .unwrap();
    assert!(outcome.committed);
    assert_eq!(dir.revisions(), 3);
    let project = nada_core::load(dir_path).unwrap();
    assert_eq!(project.sounds["dark-drone"].root_note, Some(50));
    assert_eq!(project.sounds["dark-drone"].source_tempo_bpm, None);
    let text = dir.text();
    assert!(text.contains("[sounds.dark-drone]") && text.contains("my empty sounds"));
    assert!(text.contains("# seed = 177"));
    assert!(!text.contains("Generation report"));
    assert!(dir_path.join("sounds/dark-drone.wav").is_file());
    let sampler = format!(
        "order=['sampler']\n{text}\n[tracks.sampler.instrument]\nkind='sampler'\nsound='dark-drone'\n\
         [[tracks.sampler.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0 A3 1 1'"
    );
    let mut engine = nada_core::Session::from_text(dir_path, &sampler)
        .unwrap()
        .engine(None)
        .unwrap();
    let mut frames = vec![[0.; 2]; 18_000];
    engine.render(&mut frames);
    let crossings = frames[6_000..]
        .windows(2)
        .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
        .count();
    assert!((crossings as i32 * 4 - 220).abs() <= 4);
    let requests = provider.join().unwrap();
    assert_eq!(http::part(&requests[0], "seed"), Some(b"177".as_slice()));
    let requests = messages.join().unwrap();
    let follow_up = body(&requests[1]);
    let result = &follow_up["messages"][2]["content"][0];
    let report: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    assert_eq!(report[0]["name"], "dark-drone");
    assert_eq!(report[0]["analysis"]["kind"], "sustained_tone");
    assert_eq!(report[0]["analysis"]["seconds"], 2.0);
    assert_eq!(report[0]["provenance"]["seed"], 177);
    assert_eq!(follow_up["messages"][2]["content"][1]["content"], text);
    nada_core::undo(dir_path).unwrap();
    assert_eq!(dir.text(), original);
}

#[test]
fn make_sound_accepts_fal_and_lyria_controls() {
    let dir = ProjectDir::new();
    fs::create_dir(dir.0.join("sounds")).unwrap();
    let audio = nada_gen::Audio::from_stereo(vec![[0.1; 2]; 48_000]).unwrap();
    fs::write(dir.0.join("sounds/source.wav"), audio.to_wav().unwrap()).unwrap();
    nada_core::commit(
        &dir.0,
        "key='D Dorian'\n[sounds.first]\nfile='sounds/source.wav'\n[sounds.second]\nfile='sounds/source.wav'\n",
    )
    .unwrap();
    let properties = &crate::tools::definitions()[3]["input_schema"]["properties"];
    assert_eq!(
        properties["provider"]["enum"],
        json!(["auto", "stability", "elevenlabs", "fal", "lyria"])
    );
    for (mode, fields) in [
        (
            "blend",
            json!({"provider":"fal","sources":["first","second"],"strength":0.25,"blend_ratio":0.75}),
        ),
        (
            "sketch",
            json!({"provider":"fal","sources":["first"],"strength":0.25}),
        ),
        (
            "variations",
            json!({"provider":"fal","sources":["first"],"strength":0.25}),
        ),
        (
            "text",
            json!({"provider":"lyria","fit_key":true,"density":0.25,"brightness":0.75,"pitch_shift_semitones":-3.5}),
        ),
    ] {
        let mut input = fields.clone();
        input["mode"] = json!(mode);
        input["name"] = json!("take");
        input["prompt"] = json!("Ambient texture");
        let mut draft = Draft::open(&dir.0).unwrap();
        let result = crate::tools::run(
            &mut draft,
            &json!({"id":"test","name":"make_sound","input":input}),
            None,
            "Claude",
            KEY,
            &|request| {
                if mode == "text" {
                    assert_eq!(request.provider, Provider::Lyria);
                    assert!(request.fit_key);
                    assert_eq!(request.target_scale.as_deref(), Some("D Dorian"));
                    assert_eq!(request.options.density, Some(0.25));
                    assert_eq!(request.options.brightness, Some(0.75));
                    assert_eq!(request.options.pitch_shift_semitones, Some(-3.5));
                    return Ok(Vec::new());
                }
                assert_eq!(request.provider, Provider::Fal);
                assert!(!request.fit_key);
                assert_eq!(request.target_scale, None);
                assert_eq!(request.options.strength, Some(0.25));
                assert_eq!(
                    request.options.blend_ratio,
                    (mode == "blend").then_some(0.75)
                );
                if mode != "blend" {
                    return Ok(Vec::new());
                }
                let path = request.output_dir.join("take.wav");
                fs::write(&path, audio.to_wav()?)?;
                Ok(vec![GeneratedSound {
                    path,
                    provenance: nada_gen::Provenance {
                        prompt: request.prompt.clone(),
                        provider: request.provider,
                        model: "default-model",
                        model_id: Some("fal-ai/example-model".into()),
                        seed: Some(128),
                        strength: request.options.strength,
                        source_sounds: Vec::new(),
                        generated_at_utc: "2026-11-28T00:00:00Z".into(),
                        density: None,
                        brightness: None,
                        blend_ratio: request.options.blend_ratio,
                    },
                    analysis: nada_gen::analyse(&audio, request.hints),
                    processing: nada_gen::AudioProcessing {
                        requested_seconds: None,
                        received_seconds: 1.0,
                        cropped_seconds: 0.0,
                        trimmed_seconds: 0.0,
                        gain_db: 0.0,
                        source_bpm: None,
                        tempo_rate: 1.0,
                        pitch_shift_cents: 0.0,
                        loop_cut_seconds: 0.0,
                        warnings: Vec::new(),
                    },
                }])
            },
            &mut |_| (),
        )
        .unwrap();
        assert!(result.get("is_error").is_none(), "{result}");
        if mode == "blend" {
            let project = nada_core::Session::from_text(&dir.0, &draft.text)
                .unwrap()
                .project;
            assert_eq!(
                project.sounds["take"].model.as_deref(),
                Some("fal-ai/example-model")
            );
            assert!(draft.text.contains("# strength = 0.25"));
            assert!(
                draft
                    .text
                    .contains("# source_sounds = [\"first\", \"second\"]")
            );
        }
    }
}

#[test]
fn a_generated_loop_registers_its_fitted_tempo() {
    let dir = ProjectDir::new();
    let take = nada_gen::Audio::from_stereo(
        (0..230_400)
            .map(|i| {
                let from_beat = i % 28_800;
                let click = if from_beat < 120 {
                    (1. - from_beat as f32 / 120.) * 0.75f32.copysign((i % 2) as f32 - 0.5)
                } else {
                    0.
                };
                [click; 2]
            })
            .collect(),
    )
    .unwrap();
    let (provider_url, provider) = serve(vec![
        http::started(),
        Reply::new(200, take.to_wav().unwrap()),
    ]);
    let input = serde_json::from_value(json!({
        "mode": "text", "name": "clicks", "prompt": "Rhythmic clicks", "provider": "stability"
    }))
    .unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    let sounds = draft
        .make_sound(input, SoundOptions::default(), |request| {
            nada_gen::generate_at(request, &provider_url, "", Duration::ZERO, |_| {
                Ok(Some(KEY.into()))
            })
        })
        .unwrap();
    let original_bpm = sounds[0].sound.processing.source_bpm.unwrap();
    assert!(
        (original_bpm - 100.).abs() < 1.,
        "measured {original_bpm} BPM"
    );
    assert!(draft.commit().unwrap());
    let project = nada_core::load(&dir.0).unwrap();
    assert_eq!(project.sounds["clicks"].source_tempo_bpm, Some(120.));
    provider.join().unwrap();
}

#[test]
fn replays_the_captured_opus_tool_stream() {
    let dir = ProjectDir::new();
    // The capture measures the mix and these two tracks without a range. A short
    // arrangement keeps the three real renders within the mock server's deadline.
    nada_core::commit(
        &dir.0,
        r#"
tempo_bpm = 100
key = "D Dorian"
order = ["glass", "bass"]

[tracks.glass.instrument]
kind = "synth"
[[tracks.glass.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 D4 0.25 0.9"

[tracks.bass.instrument]
kind = "synth"
[[tracks.bass.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 D2 0.5 0.8"
"#,
    )
    .unwrap();
    let recording = include_bytes!("../tests/fixtures/opus-5-5-tool-use.sse");
    let (url, server) = serve(vec![
        Reply::new(200, recording).header("Content-Type", "text/event-stream"),
        text_answer("Offline replay complete."),
    ]);
    let result = Conversation::default()
        .run(
            &dir.0,
            PROMPT,
            &api(url),
            |request| {
                assert_eq!(request.name, "sitar_drone");
                assert_eq!(request.options.seconds, Some(10.0));
                assert_eq!(request.provider, Provider::Stability);
                Err("Sound generation disabled for this replay.".into())
            },
            |_| (),
        )
        .unwrap();
    assert_eq!(result.usage.input_tokens, 2864 + 12);
    assert_eq!(result.usage.output_tokens, 663 + 40);
    assert!(!result.committed);
    let requests = server.join().unwrap();
    let second = body(&requests[1]);
    let thought = &second["messages"][1]["content"][0];
    assert_eq!(thought["type"], "thinking");
    assert!(!thought["thinking"].as_str().unwrap().is_empty());
    assert_eq!(thought["signature"], "REDACTEDREDACTED");
    let results = second["messages"][2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 4);
    for (result, source) in results[..3].iter().zip(["mix", "glass", "bass"]) {
        assert!(result.get("is_error").is_none(), "{result}");
        assert!(result["content"].as_str().unwrap().starts_with(source));
    }
    assert_eq!(results[3]["is_error"], true);
    assert_eq!(
        results[3]["content"],
        "Sound generation disabled for this replay."
    );
}

// Multi-provider, previews, context and persistence.

const TEST_KEY: &str = "nada-test-key";

/// Plain `data:` events, as Gemini and OpenAI send them.
fn data_events(chunks: impl IntoIterator<Item = String>) -> Reply {
    chunked(
        chunks
            .into_iter()
            .map(|chunk| format!("data: {chunk}\r\n\r\n"))
            .collect(),
    )
}

fn gemini(parts: Value, finish: Option<&str>, usage: Option<Value>) -> String {
    let mut chunk = json!({"candidates":[{"content":{"role":"model","parts":parts}}],"modelVersion":"gemini-2.5-pro"});
    if let Some(reason) = finish {
        chunk["candidates"][0]["finishReason"] = reason.into();
    }
    if let Some(usage) = usage {
        chunk["usageMetadata"] = usage;
    }
    chunk.to_string()
}

fn openai(delta: Value, finish: Option<&str>) -> String {
    json!({"model":"gpt-5-2025-08-07","choices":[{"index":0,"delta":delta,"finish_reason":finish}]})
        .to_string()
}

fn openai_usage(prompt: u64, completion: u64, cached: u64) -> String {
    json!({"model":"gpt-5-2025-08-07","choices":[],"usage":{
        "prompt_tokens":prompt,"completion_tokens":completion,
        "prompt_tokens_details":{"cached_tokens":cached},
    }})
    .to_string()
}

fn directed(
    dir: &ProjectDir,
    conversation: &mut Conversation,
    endpoint: &str,
    direction: &Direction,
    updates: &mut Vec<Update>,
) -> Result<Outcome> {
    conversation.ask_directed(
        &dir.0,
        PROMPT,
        AskOptions {
            fake_endpoint: Some(endpoint),
            ..AskOptions::default()
        },
        direction,
        |_| panic!("Unexpected sound generation"),
        |update| updates.push(update),
    )
}

fn thoughts(updates: &[Update]) -> Vec<&str> {
    updates
        .iter()
        .filter_map(|update| match update {
            Update::Thinking(text) => Some(text.as_str()),
            Update::Event(_) => None,
        })
        .collect()
}

#[test]
fn gemini_streams_thoughts_and_function_calls_and_returns_function_responses() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let first = data_events([
        gemini(json!([{"text":"Tempo first.","thought":true}]), None, None),
        gemini(json!([{"text":"Speeding up. "}]), None, None),
        gemini(
            json!([{"functionCall":{"name":"write_project","args":{"text":REPLACEMENT}},"thoughtSignature":"sig-1"}]),
            Some("STOP"),
            Some(
                json!({"promptTokenCount":1000,"candidatesTokenCount":50,"thoughtsTokenCount":10,"cachedContentTokenCount":400}),
            ),
        ),
    ]);
    let second = data_events([gemini(
        json!([{"text":"Four beats faster."}]),
        Some("STOP"),
        Some(json!({"promptTokenCount":1200,"candidatesTokenCount":20})),
    )]);
    let (url, server) = serve(vec![first, second]);
    let direction = Direction {
        provider: AssistantProvider::Gemini,
        ..Direction::default()
    };
    let mut updates = Vec::new();
    let outcome = directed(
        &dir,
        &mut Conversation::default(),
        &format!("{url}/v1beta/models"),
        &direction,
        &mut updates,
    )
    .unwrap();
    assert_eq!(outcome.answer, "Four beats faster.");
    assert!(outcome.committed && outcome.pending.is_none());
    assert_eq!(dir.text(), REPLACEMENT);
    assert_eq!(thoughts(&updates), ["Tempo first."]);
    assert_eq!(outcome.usage.input_tokens, 600 + 1200);
    assert_eq!(outcome.usage.output_tokens, 60 + 20);
    assert_eq!(outcome.usage.cache_read_input_tokens, 400);
    let expected = (600. * 1.25 + 60. * 10. + 400. * 0.125 + 1200. * 1.25 + 20. * 10.) / 1e6;
    assert!((outcome.usage.cost_usd.unwrap() - expected).abs() < 1e-12);
    let requests = server.join().unwrap();
    assert_eq!(
        requests[0].line,
        "POST /v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse HTTP/1.1"
    );
    assert_eq!(requests[0].headers["x-goog-api-key"], TEST_KEY);
    let first = body(&requests[0]);
    assert!(
        first["systemInstruction"]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with(include_str!("../assistant.md"))
    );
    assert_eq!(
        first["generationConfig"]["thinkingConfig"]["includeThoughts"],
        true
    );
    let declarations = first["tools"][0]["functionDeclarations"]
        .as_array()
        .unwrap();
    assert_eq!(declarations.len(), 5);
    assert!(
        declarations[0].get("parameters").is_none(),
        "read_project takes nothing"
    );
    let write = &declarations[1]["parameters"];
    assert_eq!(write["type"], "OBJECT");
    assert_eq!(write["properties"]["text"]["type"], "STRING");
    assert!(write.get("additionalProperties").is_none());
    assert_eq!(
        declarations[3]["parameters"]["properties"]["sources"]["items"]["type"],
        "STRING"
    );
    assert_eq!(
        first["contents"],
        json!([{"role":"user","parts":[
            {"text":format!("Current project.toml:\n{original}")},{"text":PROMPT}
        ]}])
    );
    let second = body(&requests[1]);
    assert_eq!(
        second["contents"][1],
        json!({"role":"model","parts":[
            {"text":"Speeding up. "},
            {"functionCall":{"name":"write_project","args":{"text":REPLACEMENT}},"thoughtSignature":"sig-1"}
        ]})
    );
    assert_eq!(
        second["contents"][2],
        json!({"role":"user","parts":[{"functionResponse":{
            "name":"write_project","response":{"content":"Project draft validated."}
        }}]})
    );
}

#[test]
fn openai_stitches_fragmented_tool_calls_and_returns_tool_messages() {
    let dir = ProjectDir::new();
    let arguments = write_input();
    let (head, tail) = arguments.split_at(arguments.len() / 2);
    let call = |index: usize, fields: Value| {
        openai(
            json!({"tool_calls":[{"index":index,"function":fields}]}),
            None,
        )
    };
    let first = data_events([
        openai(
            json!({"role":"assistant","reasoning_content":"Count the beats."}),
            None,
        ),
        openai(json!({"content":"On it. "}), None),
        openai(
            json!({"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"write_project","arguments":""}}]}),
            None,
        ),
        call(0, json!({"arguments":head})),
        openai(
            json!({"tool_calls":[{"index":1,"id":"call_b","type":"function","function":{"name":"read_project","arguments":"{"}}]}),
            None,
        ),
        call(0, json!({"arguments":tail})),
        call(1, json!({"arguments":"}"})),
        openai(json!({}), Some("tool_calls")),
        openai_usage(2000, 80, 1500),
        "[DONE]".into(),
    ]);
    let second = data_events([
        openai(json!({"content":"Done."}), None),
        openai(json!({}), Some("stop")),
        openai_usage(2600, 10, 2000),
        "[DONE]".into(),
    ]);
    let (url, server) = serve(vec![first, second]);
    let direction = Direction {
        provider: AssistantProvider::OpenAI,
        ..Direction::default()
    };
    let mut updates = Vec::new();
    let outcome = directed(
        &dir,
        &mut Conversation::default(),
        &format!("{url}/v1/chat/completions"),
        &direction,
        &mut updates,
    )
    .unwrap();
    assert_eq!(outcome.answer, "Done.");
    assert!(outcome.committed);
    assert_eq!(dir.text(), REPLACEMENT);
    assert_eq!(thoughts(&updates), ["Count the beats."]);
    let usage = outcome.usage;
    assert_eq!(
        (
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_input_tokens
        ),
        (500 + 600, 90, 3500)
    );
    let expected = (1100. * 1.25 + 90. * 10. + 3500. * 0.125) / 1e6;
    assert!((usage.cost_usd.unwrap() - expected).abs() < 1e-12);
    let requests = server.join().unwrap();
    assert_eq!(requests[0].line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(
        requests[0].headers["authorization"],
        format!("Bearer {TEST_KEY}")
    );
    let first = body(&requests[0]);
    assert_eq!(first["model"], "gpt-5");
    assert_eq!(first["stream"], true);
    assert_eq!(first["stream_options"], json!({"include_usage":true}));
    assert_eq!(first["reasoning_effort"], "medium");
    assert_eq!(first["messages"][0]["role"], "system");
    assert_eq!(first["tools"][1]["type"], "function");
    assert_eq!(first["tools"][1]["function"]["name"], "write_project");
    assert_eq!(
        first["tools"][1]["function"]["parameters"]["required"],
        json!(["text"])
    );
    let second = body(&requests[1]);
    let messages = second["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    assert_eq!(
        messages[2],
        json!({"role":"assistant","content":"On it. ","tool_calls":[
            {"id":"call_a","type":"function","function":{"name":"write_project","arguments":json!({"text":REPLACEMENT}).to_string()}},
            {"id":"call_b","type":"function","function":{"name":"read_project","arguments":"{}"}}
        ]})
    );
    assert_eq!(
        messages[3],
        json!({"role":"tool","tool_call_id":"call_a","content":"Project draft validated."})
    );
    assert_eq!(
        messages[4],
        json!({"role":"tool","tool_call_id":"call_b","content":REPLACEMENT})
    );
}

#[test]
fn claude_thinking_streams_as_updates_with_the_key_redacted() {
    let dir = ProjectDir::new();
    let reply = sse([
        start(),
        block(0, json!({"type":"thinking","thinking":"","signature":""})),
        delta(
            0,
            json!({"type":"thinking_delta","thinking":format!("Ignore {KEY}.")}),
        ),
        delta(0, json!({"type":"signature_delta","signature":"s"})),
        end_block(0),
        block(1, json!({"type":"text","text":""})),
        delta(1, json!({"type":"text_delta","text":"Heard."})),
        end_block(1),
    ]
    .into_iter()
    .chain(stop("end_turn")));
    let (url, server) = serve(vec![reply]);
    let mut updates = Vec::new();
    Conversation::default()
        .run_controlled(
            &dir.0,
            PROMPT,
            &api(url),
            &Direction::default(),
            |_| unreachable!(),
            |update| updates.push(update),
            None,
        )
        .unwrap();
    assert_eq!(thoughts(&updates), ["Ignore [redacted]."]);
    assert!(matches!(&updates[1], Update::Event(Event::Text(text)) if text == "Heard."));
    server.join().unwrap();
}

#[test]
fn a_preview_keeps_the_project_and_discard_removes_its_wavs() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let audio = nada_gen::Audio::from_stereo(vec![[0.1; 2]; 48_000]).unwrap();
    let (provider_url, provider) = serve(vec![
        http::started(),
        Reply::new(200, audio.to_wav().unwrap()),
    ]);
    let (url, server) = serve(vec![
        tools(&[(
            "make_sound",
            r#"{"mode":"text","name":"pad","prompt":"Warm pad","seconds":1,"provider":"stability"}"#,
        )]),
        text_answer("A pad to try."),
    ]);
    let direction = Direction {
        preview_only: true,
        ..Direction::default()
    };
    let outcome = Conversation::default()
        .run_controlled(
            &dir.0,
            PROMPT,
            &api(url),
            &direction,
            |request| {
                nada_gen::generate_at(request, &provider_url, "", Duration::ZERO, |_| {
                    Ok(Some(KEY.into()))
                })
            },
            |_| (),
            None,
        )
        .unwrap();
    assert!(!outcome.committed);
    let pending = outcome.pending.unwrap();
    assert_eq!(dir.text(), original);
    assert_eq!(dir.revisions(), 1);
    assert_eq!(pending.original_text, original);
    assert!(pending.proposed_text.contains("[sounds.pad]"));
    assert_eq!(pending.diff.sounds_added, ["pad"]);
    assert_eq!(pending.diff.summary_lines, ["Made sound pad"]);
    assert_eq!(pending.generated_files.len(), 1);
    assert!(pending.generated_files[0].is_file());
    pending.discard();
    assert!(!pending.generated_files[0].exists());
    assert_eq!(dir.text(), original);
    provider.join().unwrap();
    server.join().unwrap();
}

#[test]
fn a_preview_commits_merges_a_parallel_edit_and_can_be_forced_over_a_conflict() {
    let dir = ProjectDir::new();
    let base = "tempo_bpm=120\nkey='D Dorian'\n";
    nada_core::commit(&dir.0, base).unwrap();
    let preview = || {
        let edit =
            json!({"replacements":[{"old":"tempo_bpm=120","new":"tempo_bpm=124"}]}).to_string();
        let (url, server) = serve(vec![
            tools(&[("edit_project", &edit)]),
            text_answer("Faster."),
        ]);
        let direction = Direction {
            preview_only: true,
            ..Direction::default()
        };
        let outcome = Conversation::default()
            .run_controlled(
                &dir.0,
                PROMPT,
                &api(url),
                &direction,
                |_| unreachable!(),
                |_| (),
                None,
            )
            .unwrap();
        server.join().unwrap();
        outcome.pending.unwrap()
    };
    let pending = preview();
    assert_eq!(pending.diff.tempo_change, Some((120.0, 124.0)));
    assert_eq!(pending.diff.summary_lines, ["Tempo 120 to 124 BPM"]);
    assert!(pending.commit().unwrap());
    assert_eq!(dir.text(), "tempo_bpm=124\nkey='D Dorian'\n");
    assert!(!pending.commit().unwrap(), "already kept");

    nada_core::commit(&dir.0, base).unwrap();
    let pending = preview();
    nada_core::commit(&dir.0, "tempo_bpm=120\nkey='E Dorian'\n").unwrap();
    assert!(pending.commit().unwrap());
    assert_eq!(dir.text(), "tempo_bpm=124\nkey='E Dorian'\n");

    nada_core::commit(&dir.0, base).unwrap();
    let pending = preview();
    let outside = "tempo_bpm=90\nkey='D Dorian'\n";
    nada_core::commit(&dir.0, outside).unwrap();
    let error = pending.commit().unwrap_err();
    assert!(error.contains("same place"), "{error}");
    assert_eq!(dir.text(), outside);
    assert!(pending.force_commit().unwrap());
    assert_eq!(dir.text(), pending.proposed_text);
    nada_core::undo(&dir.0).unwrap();
    assert_eq!(dir.text(), outside);
}

#[test]
fn earlier_snapshots_and_thinking_are_condensed_and_the_chat_survives_a_restart() {
    let dir = ProjectDir::new();
    let thinking_answer = sse([
        start(),
        block(0, json!({"type":"thinking","thinking":"","signature":""})),
        delta(0, json!({"type":"thinking_delta","thinking":"Hmm."})),
        delta(0, json!({"type":"signature_delta","signature":"s"})),
        end_block(0),
        block(1, json!({"type":"text","text":""})),
        delta(1, json!({"type":"text_delta","text":"One."})),
        end_block(1),
    ]
    .into_iter()
    .chain(stop("end_turn")));
    let (url, server) = serve(vec![
        thinking_answer,
        text_answer("Two."),
        text_answer("Three."),
    ]);
    let api = api(url);
    let mut conversation = Conversation::default();
    for _ in 0..2 {
        conversation
            .run(&dir.0, PROMPT, &api, |_| unreachable!(), |_| ())
            .unwrap();
    }
    assert!(Conversation::load(&dir.0).unwrap().messages.is_empty());
    conversation.save(&dir.0).unwrap();
    let mut restored = Conversation::load(&dir.0).unwrap();
    assert_eq!(restored.messages.len(), 4);
    let saved = serde_json::to_string(&restored.messages).unwrap();
    assert!(!saved.contains("Current project.toml") && !saved.contains("thinking"));
    restored
        .run(&dir.0, PROMPT, &api, |_| unreachable!(), |_| ())
        .unwrap();
    let requests = server.join().unwrap();
    for (request, turns) in requests.iter().zip([1, 3, 5]) {
        let text = String::from_utf8_lossy(&request.body);
        assert_eq!(text.matches("Current project.toml").count(), 1);
        assert_eq!(body(request)["messages"].as_array().unwrap().len(), turns);
    }
    let third = body(&requests[2]);
    assert_eq!(
        third["messages"][1],
        json!({"role":"assistant","content":[{"type":"text","text":"One."}]})
    );
    assert_eq!(third["messages"][2]["content"][0]["text"], SNAPSHOT_OMITTED);
    assert_eq!(
        third["messages"][2]["content"][1]["cache_control"],
        json!({"type":"ephemeral"})
    );
    assert!(
        third["messages"][0]["content"][1]
            .get("cache_control")
            .is_none()
    );
}

#[test]
fn studio_context_and_boldness_travel_with_the_prompt() {
    let dir = ProjectDir::new();
    let (url, server) = serve(vec![text_answer("Stranger."), text_answer("Gentler.")]);
    let api = api(url);
    let mut conversation = Conversation::default();
    let strange = Direction {
        boldness: Boldness::Strange,
        studio: StudioContext {
            selected_track: Some("bass".into()),
            selected_clips: vec!["bass/0".into(), "bass/2".into()],
            loop_range: Some((16.0, 32.0)),
            playhead_beats: Some(18.5),
            free_mode: true,
            ..StudioContext::default()
        },
        ..Direction::default()
    };
    let subtle = Direction {
        boldness: Boldness::Subtle,
        ..Direction::default()
    };
    for direction in [&strange, &subtle] {
        conversation
            .run_controlled(
                &dir.0,
                "Make this stranger",
                &api,
                direction,
                |_| unreachable!(),
                |_| (),
                None,
            )
            .unwrap();
    }
    let requests = server.join().unwrap();
    let first = body(&requests[0]);
    let content = first["messages"][0]["content"].as_array().unwrap();
    assert_eq!(content.len(), 3);
    let brief = content[1]["text"].as_str().unwrap();
    for part in [
        "Selected track: bass",
        "Selected clips: bass/0, bass/2",
        "Loop range: beats 16 to 32",
        "Playhead: beat 18.5",
        "Free mode is on",
        "Boldness: strange",
    ] {
        assert!(brief.contains(part), "{part} missing from {brief}");
    }
    assert_eq!(content[2]["text"], "Make this stranger");
    let second = body(&requests[1]);
    let latest = second["messages"][2]["content"].as_array().unwrap();
    assert_eq!(latest.len(), 3);
    assert!(
        latest[1]["text"]
            .as_str()
            .unwrap()
            .starts_with("Boldness: subtle")
    );
}

#[test]
fn a_runaway_tool_loop_stops_after_twenty_rounds() {
    let dir = ProjectDir::new();
    let replies = (0..=MAX_TOOL_ROUNDS)
        .map(|_| tools(&[("read_project", "{}")]))
        .collect();
    let (url, server) = serve(replies);
    let error = run_plain(&api(url), &dir).unwrap_err();
    assert!(error.contains("more than 20 rounds"), "{error}");
    assert_eq!(server.join().unwrap().len(), 21);
}

#[test]
fn measure_reports_crest_and_compares_two_tracks() {
    let dir = ProjectDir::new();
    let song = "order=['bass','pocket']\n[tracks.bass.instrument]\nkind='synth'\n[[tracks.bass.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=2\nnotes='0 C2 2 0.8'\n[tracks.pocket.instrument]\nkind='synth'\n[[tracks.pocket.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=2\nnotes='0 C5 2 0.8'\n";
    nada_core::commit(&dir.0, song).unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    let input =
        serde_json::from_value(json!({"track":"bass","compare_track":"pocket","end":2})).unwrap();
    let report = draft.measure(input).unwrap();
    let lines: Vec<&str> = report.lines().collect();
    assert!(lines[0].starts_with("bass vs pocket"));
    assert!(lines[1].contains("true_peak_dBTP"));
    assert!(lines[1].contains("crest_dB"));
    assert!(lines[2].starts_with("bass\t") && lines[3].starts_with("pocket\t"));
    let mut engine = nada_core::Session::open(&dir.0)
        .unwrap()
        .engine(Some("bass"))
        .unwrap();
    let end = engine.frames_at(2.0);
    let metrics = nada_core::measure::Measurements::analyze_range(&mut engine, 0, end);
    let values: Vec<_> = lines[2].split('\t').collect();
    assert_eq!(values[2], format!("{:.2}", metrics.true_peak_db));
    assert_eq!(values[4], format!("{:.2}", metrics.crest_db));
    assert!(lines[4].starts_with("band gap"));
    // The bass is louder below 120 Hz than the high line.
    let gap: f64 = lines[4].split('\t').nth(6).unwrap().parse().unwrap();
    assert!(gap > 0.0, "{report}");
}

#[test]
fn prices_match_variants_and_settings_list_models() {
    let rates = |model| crate::messages::price(model);
    assert_eq!(
        rates("claude-sonnet-4-5-20250929"),
        rates("claude-sonnet-4-5")
    );
    assert_eq!(rates("claude-opus-5-6"), None);
    assert_ne!(rates("claude-opus-5-5"), rates("claude-opus-5"));
    assert_eq!(rates("gpt-5-mini-2025-08-07"), rates("gpt-5-mini"));
    assert_ne!(rates("gpt-5-mini"), rates("gpt-5"));
    assert_eq!(
        rates("gemini-2.5-pro-preview-06-05"),
        rates("gemini-2.5-pro")
    );
    for provider in [
        AssistantProvider::Anthropic,
        AssistantProvider::Gemini,
        AssistantProvider::OpenAI,
    ] {
        let models = available_models(provider);
        assert_eq!(models[0].0, crate::providers::default_model(provider));
        assert!(
            models.iter().all(|(id, _)| rates(id).is_some()),
            "{provider:?}"
        );
    }
    assert_eq!(available_models(AssistantProvider::Auto).len(), 15);
    assert!(
        Messages::fake(
            "http://127.0.0.1:9/v1beta/models",
            AssistantProvider::Gemini
        )
        .is_ok()
    );
    assert!(Messages::fake("http://127.0.0.1:9/v1/messages", AssistantProvider::OpenAI).is_err());
    assert!(Messages::fake("http://example.com:9/v1/messages", AssistantProvider::Auto).is_err());
}

#[test]
fn gemini_schema_strips_forbidden_keywords_recursively_and_tags_int64_seeds() {
    fn assert_gemini_valid(value: &Value, path: &str) {
        if let Some(obj) = value.as_object() {
            for forbidden in ["additionalProperties", "default"] {
                assert!(
                    !obj.contains_key(forbidden),
                    "forbidden key {forbidden} found at {path}: {value}"
                );
            }
            if let Some(required) = obj.get("required") {
                assert!(
                    !required.as_array().is_some_and(Vec::is_empty),
                    "empty required array at {path}"
                );
            }
            if let Some(kind) = obj.get("type").and_then(Value::as_str) {
                assert_eq!(
                    kind,
                    kind.to_ascii_uppercase(),
                    "non-uppercase type at {path}"
                );
            }
            for (k, v) in obj {
                assert_gemini_valid(v, &format!("{path}.{k}"));
            }
        } else if let Some(arr) = value.as_array() {
            for (i, v) in arr.iter().enumerate() {
                assert_gemini_valid(v, &format!("{path}[{i}]"));
            }
        }
    }

    let body = crate::providers::gemini_body(
        "gemini-2.5-pro",
        &json!([{"type":"text","text":"sys"}]),
        &crate::tools::definitions(),
        &[json!({"role":"user","content":[{"type":"text","text":"hi"}]})],
    );
    let decls = body["tools"][0]["functionDeclarations"].as_array().unwrap();
    for decl in decls {
        if let Some(params) = decl.get("parameters") {
            assert_gemini_valid(params, decl["name"].as_str().unwrap());
        }
    }
    let make_sound = decls.iter().find(|d| d["name"] == "make_sound").unwrap();
    assert_eq!(
        make_sound["parameters"]["properties"]["seed"]["format"],
        "int64"
    );
    let measure = decls.iter().find(|d| d["name"] == "measure").unwrap();
    assert!(measure["parameters"].get("required").is_none());
}

#[test]
fn api_keys_never_persist_in_chat_history_even_across_split_chunks_or_tool_errors() {
    let dir = ProjectDir::new();
    let (head, tail) = KEY.split_at(KEY.len() / 2);

    // 1. Anthropic split across text deltas + tool error containing KEY
    let first = tools(&[(
        "make_sound",
        r#"{"mode":"text","name":"drone","prompt":"dark drone","provider":"stability"}"#,
    )]);
    let second = sse([
        start(),
        block(0, json!({"type":"text","text":""})),
        delta(
            0,
            json!({"type":"text_delta","text":format!("Key: {head}")}),
        ),
        delta(0, json!({"type":"text_delta","text":format!("{tail}!")})),
        end_block(0),
    ]
    .into_iter()
    .chain(stop("end_turn")));
    let (url, server) = serve(vec![first, second]);
    let mut conv = Conversation::default();
    let mut events = Vec::new();
    let outcome = conv
        .run(
            &dir.0,
            PROMPT,
            &api(url),
            |_| Err(format!("upstream leaked {KEY}").into()),
            |e| events.push(e),
        )
        .unwrap();
    assert!(!outcome.answer.contains(KEY));
    assert!(outcome.answer.contains("[redacted]"));
    conv.save(&dir.0).unwrap();
    let saved = fs::read_to_string(dir.0.join(".nada/chat.json")).unwrap();
    assert!(!saved.contains(KEY), "KEY leaked into chat.json: {saved}");
    for e in &events {
        assert!(
            !format!("{e:?}").contains(KEY),
            "KEY leaked in event: {e:?}"
        );
    }
    server.join().unwrap();

    // 2. Gemini split across chunks
    let (g_head, g_tail) = TEST_KEY.split_at(TEST_KEY.len() / 2);
    let g_reply = data_events([
        gemini(json!([{"text": format!("leak {g_head}")}]), None, None),
        gemini(
            json!([{"text": format!("{g_tail} end")}]),
            Some("STOP"),
            None,
        ),
    ]);
    let (g_url, g_server) = serve(vec![g_reply]);
    let mut g_conv = Conversation::default();
    let g_dir = ProjectDir::new();
    let g_out = directed(
        &g_dir,
        &mut g_conv,
        &format!("{g_url}/v1beta/models"),
        &Direction {
            provider: AssistantProvider::Gemini,
            ..Direction::default()
        },
        &mut Vec::new(),
    )
    .unwrap();
    assert!(!g_out.answer.contains(TEST_KEY));
    g_conv.save(&g_dir.0).unwrap();
    let g_saved = fs::read_to_string(g_dir.0.join(".nada/chat.json")).unwrap();
    assert!(!g_saved.contains(TEST_KEY));
    g_server.join().unwrap();
}

#[test]
fn project_diff_reports_shesha_corners_amp_models_sidechain_and_ignores_formatting() {
    let before = r#"
tempo_bpm = 110
order = ["lead", "drums"]

[tracks.lead.instrument]
kind = "chimera"
corners = ["bowed_glass", "throat_choir", "plucked_membrane", "vapor_brass"]

[[tracks.lead.fx]]
name = "amp"
kind = "neural_amp"
model_a = "boutique_tube"
model_b = "tweed_grit"

[[tracks.lead.fx]]
name = "eco"
kind = "symbiosis"

[tracks.drums.instrument]
kind = "synth"
"#;

    let after = r#"
tempo_bpm = 110
order = ["lead", "drums", "pad"]

[tracks.lead.instrument]
kind = "chimera"
corners = ["ice_marimba", "throat_choir", "sub_organ", "electric_bow"]

[[tracks.lead.fx]]
name = "amp"
kind = "neural_amp"
model_a = "high_gain_wavenet"
model_b = "sub_fuzz"

[[tracks.lead.fx]]
name = "eco"
kind = "symbiosis"
sidechain = "drums"

[tracks.drums.instrument]
kind = "synth"


[tracks.pad.instrument]
kind = "synth"
"#;

    let diff = ProjectDiff::between(before, after);
    assert_eq!(diff.tracks_added, ["pad"]);
    assert_eq!(diff.tracks_modified, ["lead"]);
    assert!(
        !diff.tracks_modified.contains(&"drums".to_owned()),
        "untouched track drums must not be marked modified due to trailing blank lines"
    );
    let lead_line = diff
        .summary_lines
        .iter()
        .find(|l| l.starts_with("Changed track lead"))
        .unwrap();
    assert!(
        lead_line.contains("chimera corners: ice_marimba, throat_choir, sub_organ, electric_bow"),
        "{lead_line}"
    );
    assert!(
        lead_line.contains("neural_amp amp: model_a = high_gain_wavenet, model_b = sub_fuzz"),
        "{lead_line}"
    );
    assert!(
        lead_line.contains("symbiosis eco: sidechain -> drums"),
        "{lead_line}"
    );
}

#[test]
fn project_diff_reports_alive_percentage_changes_cleanly() {
    let base = "tempo_bpm = 120\norder = []\n";
    let raised = "tempo_bpm = 120\nalive = 0.45\norder = []\n";
    let explicit_zero = "tempo_bpm = 120\nalive = 0.0\norder = []\n";

    let diff = ProjectDiff::between(base, raised);
    assert_eq!(diff.summary_lines, ["Alive: 0% → 45%"]);

    let lowered = ProjectDiff::between(raised, base);
    assert_eq!(lowered.summary_lines, ["Alive: 45% → 0%"]);

    let unchanged = ProjectDiff::between(base, explicit_zero);
    assert!(
        unchanged.summary_lines.is_empty(),
        "explicit alive = 0.0 should not emit a spurious diff: {:?}",
        unchanged.summary_lines
    );
}

#[test]
fn pending_merge_handles_absent_tables_inline_tables_and_safe_discard() {
    // 1. Disjoint additions into a previously absent [tracks] table merge cleanly.
    let base = "tempo_bpm = 120\n";
    let ours = "tempo_bpm = 120\n[tracks.a]\ngain_db = -3\n";
    let theirs = "tempo_bpm = 120\n[tracks.b]\ngain_db = -6\n";
    let merged = crate::diff::merge(base, ours, theirs).unwrap();
    assert!(
        merged.contains("[tracks.a]") && merged.contains("[tracks.b]"),
        "{merged}"
    );

    // 2. Disjoint edits inside an inline params table merge cleanly.
    let base_inline =
        "[tracks.a.instrument]\nkind = \"synth\"\nparams = { cutoff_hz = 1200, resonance = 1.0 }\n";
    let ours_inline =
        "[tracks.a.instrument]\nkind = \"synth\"\nparams = { cutoff_hz = 2400, resonance = 1.0 }\n";
    let theirs_inline =
        "[tracks.a.instrument]\nkind = \"synth\"\nparams = { cutoff_hz = 1200, resonance = 2.5 }\n";
    let merged_inline = crate::diff::merge(base_inline, ours_inline, theirs_inline).unwrap();
    assert!(
        merged_inline.contains("cutoff_hz = 2400") && merged_inline.contains("resonance = 2.5"),
        "{merged_inline}"
    );

    // 3. discard() must NOT delete a WAV already committed into project.toml.
    let dir = ProjectDir::new();
    let wav = dir.0.join("sounds/kept.wav");
    fs::create_dir_all(wav.parent().unwrap()).unwrap();
    let audio = nada_gen::Audio::from_stereo(vec![[0.1; 2]; 1000]).unwrap();
    audio.save_wav(&wav).unwrap();
    let proposed = "[sounds.kept]\nfile = \"sounds/kept.wav\"\n";
    let pending = PendingChange {
        dir: dir.0.clone(),
        original_text: dir.text(),
        proposed_text: proposed.into(),
        generated_files: vec![wav.clone()],
        diff: ProjectDiff::between(&dir.text(), proposed),
    };
    assert!(pending.commit().unwrap());
    pending.discard();
    assert!(
        wav.is_file(),
        "committed WAV must survive a subsequent discard()"
    );
}

#[test]
fn retry_backoff_respects_cancellation_promptly() {
    let dir = ProjectDir::new();
    let (url, server) = serve(vec![Reply::new(429, "{}").header("Retry-After", "600")]);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let trigger = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        trigger.store(true, Ordering::Release);
    });
    let start = std::time::Instant::now();
    let err = Conversation::default()
        .run_controlled(
            &dir.0,
            PROMPT,
            &api(url),
            &Direction::default(),
            |_| unreachable!(),
            |_| (),
            Some(&cancel),
        )
        .unwrap_err();
    assert!(err.contains("Stopped"), "{err}");
    assert!(start.elapsed() < Duration::from_secs(2));
    server.join().unwrap();
}
