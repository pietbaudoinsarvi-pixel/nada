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
    // Split inside the event fields as well as between them, over chunked HTTP.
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
    assert_eq!(first["messages"][0], second["messages"][0]);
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
        .make_sound(input, |request| {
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
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let sounds = dir.0.join("sounds");
    fs::create_dir(&sounds).unwrap();
    for entry in fs::read_dir(example.join("sounds")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), sounds.join(entry.file_name())).unwrap();
    }
    fs::copy(
        example.join(nada_core::PROJECT_FILE),
        dir.0.join(nada_core::PROJECT_FILE),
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
    assert!(
        results[..3]
            .iter()
            .all(|result| result.get("is_error").is_none())
    );
    assert_eq!(results[3]["is_error"], true);
    assert_eq!(
        results[3]["content"],
        "Sound generation disabled for this replay."
    );
}
