#[path = "../../nada-gen/src/test_http.rs"]
mod http;

use super::*;

#[test]
fn master_action_resolves_names_and_checks_the_same_rules_in_reply_tags() {
    let input = r#"{"masters":["Bach","J DILLA","king_crimson",""]}"#;
    assert!(
        StudioAction::parse_json(input)
            .unwrap_err()
            .starts_with("masters:")
    );
    let input = r#"{"masters":["Bach","J DILLA","king_crimson"]}"#;
    let action = StudioAction::parse_json(input).unwrap();
    assert_eq!(
        action.masters.as_deref().unwrap(),
        ["js_bach", "j_dilla", "king_crimson"]
    );
    let tag = format!("<nada-actie label=\"Zet deze meesters aan\">{input}</nada-actie>");
    assert_eq!(parse_reply_tags(&tag).actions[0].action, action);
    for input in [
        r#"{"masters":["onbekende naam"]}"#,
        r#"{"masters":[5]}"#,
        r#"{"masters":null}"#,
    ] {
        assert!(StudioAction::parse_json(input).is_err(), "{input}");
    }
    let clear = StudioAction::parse_json(r#"{"masters":[]}"#).unwrap();
    assert_eq!(clear.masters, Some(Vec::new()));
    assert_eq!(
        parse_reply_tags(r#"<nada-actie>{"masters":[]}</nada-actie>"#).actions[0].label,
        "Wis de meesters"
    );
}

#[test]
fn master_selection_is_backward_compatible_and_reaches_the_cloud_requests() {
    let legacy: StudioContext = serde_json::from_str(r#"{"surface":"Guide"}"#).unwrap();
    assert!(legacy.active_masters.is_empty());
    let studio: StudioContext =
        serde_json::from_str(r#"{"active_masters":["js_bach","j_dilla","king_crimson"]}"#).unwrap();
    let dir = ProjectDir::new();
    let direction = Direction {
        studio,
        ..Direction::default()
    };
    let content = direction.turn_content(&dir.text(), None, PROMPT, false);
    let skill = find_master("Bach").unwrap().skill.trim_end();
    let messages = vec![json!({"role":"user","content":content})];
    let system = json!([]);
    let tools = tools::definitions();
    for wire in [
        json!({"messages":messages}),
        providers::gemini_body("gemini-2.5-pro", &system, &tools, &messages),
        providers::openai_body("gpt-5", "medium", &system, &tools, &messages),
    ] {
        let wire = wire.to_string();
        for expected in [
            skill,
            "Synthese-regel voor combinaties",
            "# J Dilla",
            "# King Crimson",
        ] {
            let escaped = serde_json::to_string(expected).unwrap();
            assert!(wire.contains(escaped.trim_matches('"')), "{expected}");
        }
    }
    let conversation = Conversation {
        messages,
        ..Conversation::default()
    };
    assert_eq!(
        conversation.visible_turns(),
        [(PROMPT.into(), String::new())]
    );
    conversation.save(&dir.0).unwrap();
    let history = fs::read_to_string(dir.0.join(CHAT_FILE)).unwrap();
    assert!(!history.contains(masters::PROMPT_HEADING));
}

#[test]
fn selecting_masters_via_tool_supplies_the_skills_that_turn_and_clears_afterward() {
    let dir = ProjectDir::new();
    let mut draft = Draft::open(&dir.0).unwrap();
    let mut actions = Vec::new();
    let block = |input| json!({"id":"1","name":"control_studio","input":{"masters":input}});
    let mut call = |input| {
        tools::run(
            &mut draft,
            &mut actions,
            None,
            &block(input),
            None,
            "Test",
            KEY,
            &|_| unreachable!(),
            &mut |_| (),
        )
        .unwrap()
    };
    let selected = call(json!(["J Dilla", "Bach"]));
    let clear = call(json!([]));
    let (summary, brief) = masters::tool_master_brief(&selected).unwrap();
    assert!(summary.contains("masters=[j_dilla,js_bach]"));
    assert!(brief.contains("Synthese-regel voor combinaties"));
    assert!(brief.contains("# Johann Sebastian Bach"));
    assert_eq!(
        actions[0].masters.as_deref().unwrap(),
        ["j_dilla", "js_bach"]
    );
    assert_eq!(actions[1].masters, Some(Vec::new()));
    assert_eq!(
        masters::tool_master_brief(&clear).unwrap().1,
        masters::NO_MASTERS_PROMPT
    );
    let mut messages = [json!({"role":"user","content":[selected,clear]})];
    condense(&mut messages);
    assert!(!messages[0].to_string().contains(masters::PROMPT_HEADING));
}

#[cfg(unix)]
#[test]
fn agy_activates_masters_and_stages_a_validated_edit_in_the_same_turn() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    reset_agy();
    let dir = ProjectDir::new();
    let original = dir.text();
    let api = agy_fixture(
        &dir,
        r#"
printf '%s\n' '{"event":"init","conversation_id":"masters","init":{}}'
IFS= read -r turn
case "$turn" in *'Geen actieve meesters'*'Zet Bach en J Dilla aan'*) ;; *) exit 20;; esac
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"<nada-tool>{\"name\":\"control_studio\",\"input\":{\"masters\":[\"Bach\",\"J Dilla\"]}}</nada-tool>"}}'
IFS= read -r turn
case "$turn" in *'Synthese-regel'*'Johann Sebastian Bach'*'# J Dilla'*) ;; *) exit 21;; esac
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"<nada-tool>{\"name\":\"edit_project\",\"input\":{\"replacements\":[{\"old\":\"tempo_bpm = 120\",\"new\":\"tempo_bpm = 118\"}]}}</nada-tool>"}}'
IFS= read -r turn
case "$turn" in *'Project draft validated.'*) ;; *) exit 22;; esac
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"<nada-tool>{\"name\":\"edit_project\",\"input\":{\"replacements\":[{\"old\":\"tempo_bpm = 118\",\"new\":\"tempo_bpm = 112\"}]}}</nada-tool>"}}'
IFS= read -r turn
case "$turn" in *'Project draft validated.'*) ;; *) exit 24;; esac
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"De partijen krijgen iets meer lucht."}}'
while IFS= read -r turn; do
    case "$turn" in *'Geen actieve meesters'*) ;; *) exit 23;; esac
    printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"We luisteren zonder lens."}}'
done
"#,
    );
    let mut conversation = Conversation::default();
    let direction = Direction {
        preview_only: true,
        ..Direction::default()
    };
    let mut updates = Vec::new();
    let outcome = conversation
        .run_controlled(
            &dir.0,
            "Zet Bach en J Dilla aan en geef mijn stuk meer lucht.",
            &api,
            &direction,
            |_| unreachable!(),
            |update| updates.push(update),
            None,
        )
        .unwrap();
    assert_eq!(
        outcome.studio_actions[0].masters.as_deref().unwrap(),
        ["js_bach", "j_dilla"]
    );
    assert!(
        outcome
            .pending
            .unwrap()
            .proposed_text
            .contains("tempo_bpm = 112")
    );
    let mut snapshots = Vec::new();
    let mut tools_started = 0;
    let mut final_seen = false;
    for update in &updates {
        match update {
            Update::LiveDraft {
                proposed_text,
                summary,
            } => {
                assert!(!final_seen, "a draft arrived after the final answer");
                let bpm = Project::parse(proposed_text).unwrap().tempo_bpm;
                assert_eq!(summary, &format!("Tempo naar {bpm} BPM"));
                snapshots.push((tools_started, bpm));
            }
            Update::Event(Event::ToolStarted(_)) => tools_started += 1,
            Update::Event(Event::Final(_)) => final_seen = true,
            _ => {}
        }
    }
    assert!(final_seen);
    assert_eq!(snapshots, [(2, 118.), (3, 112.)]);
    assert_eq!(original, dir.text());
    assert!(!updates.iter().any(
        |update| matches!(update, Update::Event(Event::Text(text)) if text.contains("<nada-tool>"))
    ));
    let next = conversation
        .run_controlled(
            &dir.0,
            "Luister zonder lens.",
            &api,
            &direction,
            |_| unreachable!(),
            |_| (),
            None,
        )
        .unwrap();
    assert!(next.answer.contains("zonder lens"));
    assert_eq!(conversation.visible_turns().len(), 2);
    reset_agy();
}

#[test]
fn agent_can_write_and_tune_pitched_bass_beside_a_kit_and_a_locked_countervoice() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let mut draft = Draft::open(&dir.0).unwrap();
    let text = r#"tempo_bpm = 142
order = ["slag", "bas", "klei"]
[tracks.bas.instrument]
kind = "sub808"
[tracks.bas.instrument.params]
glide_ms = 115
punch = 0.6
grit = 0.4
release_ms = 650

[tracks.slag.instrument]
kind = "kit"
[tracks.slag.instrument.params]
style = "nacht_808"
clip = 0.25

[tracks.klei.instrument]
kind = "kala"
[tracks.klei.instrument.params]
tegenstem = "3/8"
"#;
    for (name, input) in [
        ("write_project", json!({"text": text})),
        (
            "edit_project",
            json!({"replacements": [{"old": "glide_ms = 115", "new": "glide_ms = 255"}]}),
        ),
    ] {
        let reply = tools::run(
            &mut draft,
            &mut Vec::new(),
            None,
            &json!({"id":"1","name":name,"input":input}),
            None,
            "Test",
            KEY,
            &|_| unreachable!(),
            &mut |_| (),
        )
        .unwrap();
        assert!(reply.get("is_error").is_none(), "{reply}");
    }
    let project = Project::parse(&draft.pending().proposed_text).unwrap();
    assert_eq!(
        project.tracks["bas"].instrument.as_ref().unwrap().params["glide_ms"],
        nada_core::project::Setting::Number(255.)
    );
    assert_eq!(original, dir.text());
}

#[test]
fn agent_drapes_discipline_as_a_preview_over_existing_notes() {
    let dir = ProjectDir::new();
    let mut project = Project::parse(&dir.text()).unwrap();
    let mut track = nada_core::project::Track {
        instrument: Some(nada_core::project::Device {
            kind: "guitar".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    track.clips.push(nada_core::project::Clip::Notes(
        nada_core::project::NoteClip {
            start_beats: 0.0,
            length_beats: 16.0,
            loop_beats: Some(4.0),
            notes: "0 E4 0.8 0.8\n2 G4 0.8 0.6".into(),
        },
    ));
    let original_clips = track.clips.clone();
    project.order.push("gitaar".into());
    project.tracks.insert("gitaar".into(), track);
    let original = format!("# Gitaarproef\n{}", project.to_text().unwrap());
    let id = nada_core::songkits::SongKitId::KingCrimsonDiscipline;
    assert_eq!(drape_songkit_text(&original, id, 0.0).unwrap(), original);
    fs::write(dir.0.join(nada_core::PROJECT_FILE), &original).unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    let drape = json!({"id":"1","name":"drape_songkit","input":{
        "soul":"Frippertronics","strength":0.8
    }});
    let result = tools::run(
        &mut draft,
        &mut Vec::new(),
        None,
        &drape,
        None,
        "Test",
        KEY,
        &|_| unreachable!(),
        &mut |_| (),
    )
    .unwrap();
    assert!(result.get("is_error").is_none(), "{result}");
    let pending = draft.pending();
    let draped = Project::parse(&pending.proposed_text).unwrap();
    assert_eq!(draped.tracks["gitaar"].clips, original_clips);
    assert!(
        draped.tracks["gitaar"]
            .fx
            .iter()
            .any(|fx| fx.kind == "memory")
    );
    assert_eq!(original, dir.text());
}

#[test]
fn direction_tells_agent_the_start_sketch_has_no_saved_user_project() {
    let mut direction = Direction::default();
    direction.studio.surface = Some("Start".into());
    direction.studio.unsaved_sketch = true;
    let brief = direction.brief().unwrap();
    assert!(brief.contains("unsaved Start sketch"));
    assert!(brief.contains("No user project file has been saved to disk yet"));
    assert!(brief.contains("Never claim you saved or opened a project file"));

    direction.studio.surface = Some("Kweek".into());
    assert!(direction.brief().unwrap().contains("unsaved Start sketch"));
    direction.studio.unsaved_sketch = false;
    assert!(!direction.brief().unwrap().contains("unsaved Start sketch"));
}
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
        agy: None,
        provider: AssistantProvider::Anthropic,
        url: format!("{url}/v1/messages"),
        key: KEY.into(),
        model: DEFAULT_MODEL.into(),
        effort: "medium".into(),
    }
}

#[test]
fn agy_provider_parses_and_resolves_without_a_key() {
    assert_eq!(" AGY ".parse::<Provider>().unwrap(), Provider::Agy);
    assert_eq!(Provider::Agy.id(), "agy");
    assert_eq!(providers::label(Provider::Agy), "AGY CLI (Neon)");
    assert_eq!(providers::default_model(Provider::Agy), "gemini-4-neon");
    assert_eq!(
        providers::resolve(Provider::Auto, Some("gemini-4-neon")).unwrap(),
        Provider::Agy,
    );
    assert_eq!(
        providers::resolve(Provider::Auto, Some("gemini-2.5-pro")).unwrap(),
        Provider::Gemini,
    );
    assert_eq!(
        providers::resolve(Provider::Agy, Some("custom")).unwrap(),
        Provider::Agy,
    );
}

#[cfg(unix)]
fn agy_fixture(project: &ProjectDir, script: &str) -> Messages {
    use std::os::unix::fs::PermissionsExt;
    let binary = project.0.join("agy");
    fs::write(&binary, format!("#!/bin/sh\n{script}")).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    Messages {
        provider: Provider::Agy,
        agy: Some(binary),
        url: String::new(),
        key: String::new(),
        model: agy::DEFAULT_MODEL.into(),
        effort: String::new(),
    }
}

#[cfg(unix)]
static AGY_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(unix)]
fn agy_conversation_turn(
    conversation: &mut Conversation,
    dir: &ProjectDir,
    api: &Messages,
    prompt: &str,
    emit: impl FnMut(Update),
    cancel: Option<&AtomicBool>,
) -> Result<Outcome> {
    conversation.run_controlled(
        &dir.0,
        prompt,
        api,
        &Direction {
            studio: StudioContext {
                surface: Some("Start".into()),
                ..Default::default()
            },
            ..Default::default()
        },
        |_| panic!("AGY text turn cannot call generation"),
        emit,
        cancel,
    )
}

#[cfg(unix)]
#[test]
fn agy_retries_a_rejected_model_and_reuses_the_fallback() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let dir = ProjectDir::new();
    let original = dir.text();
    let mut api = agy_fixture(
        &dir,
        r#"
[ "$1 $2 $3 $4 $5 $6" = "--print= --input-format stream-json --output-format stream-json --disable-slash-commands" ] || exit 5
[ "$NO_COLOR" = "1" ] && [ "$PWD" = "${TMPDIR:-/tmp}" ] || exit 6
shift 6
if [ "$1" = "--model" ]; then
    [ "$2" = "gemini-4-neon" ] || exit 7
    echo "Unknown model gemini-4-neon" >&2
    echo "rejected" >> "$0.rejected"
    exit 2
fi
[ "$*" = "--effort high" ] || exit 8
printf '%s\n' '{"event":"init","conversation_id":"test","init":{}}'
while IFS= read -r turn; do
    case "$turn" in
        *'Current project.toml:'*'How do I hear the wood?'*) ;;
        *) exit 9 ;;
    esac
    echo "$$" >> "$0.pid"
    printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"Listen for the ring after the lift."}}'
done
"#,
    );
    api.effort = "high".into();
    let mut conversation = Conversation::default();
    for _ in 0..2 {
        let mut events = Vec::new();
        let answer = agy_conversation_turn(
            &mut conversation,
            &dir,
            &api,
            "How do I hear the wood?",
            |event| events.push(event),
            None,
        )
        .unwrap();
        assert_eq!(answer.answer, "Listen for the ring after the lift.");
        assert!(matches!(&events[0], Update::Event(Event::Text(text)) if *text == answer.answer));
        assert!(matches!(&events[1], Update::Event(Event::Final(text)) if *text == answer.answer));
    }
    assert_eq!(
        fs::read_to_string(dir.0.join("agy.rejected"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let pids = fs::read_to_string(dir.0.join("agy.pid")).unwrap();
    let pids = pids.lines().collect::<Vec<_>>();
    assert_eq!(pids[0], pids[1]);
    assert_eq!(dir.text(), original);
    reset_agy();
}

#[cfg(unix)]
#[test]
fn agy_prewarms_streams_deltas_reuses_one_process_and_resets() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    reset_agy();
    let dir = ProjectDir::new();
    let mut api = agy_fixture(
        &dir,
        r#"
echo $$ >> "$0.pids"
echo 'non-JSON diagnostic on stdout'
printf '%s\n' '{"event":"init","conversation_id":"mock","init":{}}'
count=0
while IFS= read -r turn; do
    count=$((count + 1))
    printf '%s\n' "$turn" >> "$0.input"
    case "$count" in
        1) printf '%s\n' '{"event":"step_update","step_update":{"step_type":"agent_response","thinking_delta":"Luistert."}}' ;;
        *) printf '%s\n' '{"event":"step_update","step_update":{"step_type":"agent_response","thought_delta":"Denkt verder."}}' ;;
    esac
    printf '%s\n' '{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"Hoor "}}'
    for attempt in $(seq 1 100); do
        [ -f "$0.ack.$count" ] && break
        sleep 0.02
    done
    [ -f "$0.ack.$count" ] || exit 12
    printf '%s\n' '{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"de staart."}}'
    printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"Hoor de staart.","usage":{"input_tokens":100,"output_tokens":8,"cache_read_input_tokens":89}}}'
done
"#,
    );
    api.model.clear();
    agy::warm_binary(api.agy.as_deref().unwrap());
    assert!(agy_is_warm());
    let first_pid = fs::read_to_string(dir.0.join("agy.pids")).unwrap();
    assert_eq!(first_pid.lines().count(), 1);

    let mut conversation = Conversation::default();
    for (index, prompt) in ["Eerste vraag", "Nieuwe vraag"].into_iter().enumerate() {
        let mut updates = Vec::new();
        let outcome = agy_conversation_turn(
            &mut conversation,
            &dir,
            &api,
            prompt,
            |update| {
                if matches!(&update, Update::Event(Event::Text(chunk)) if chunk == "Hoor ") {
                    fs::write(dir.0.join(format!("agy.ack.{}", index + 1)), "").unwrap();
                }
                updates.push(update);
            },
            None,
        )
        .unwrap();
        assert!(
            matches!(&updates[0], Update::Thinking(thinking) if thinking == ["Luistert.", "Denkt verder."][index])
        );
        assert!(matches!(&updates[2], Update::Event(Event::Text(text)) if text == "de staart."));
        assert_eq!(outcome.answer, "Hoor de staart.");
        assert_eq!(outcome.usage.cache_read_input_tokens, 89);
    }
    let input = fs::read_to_string(dir.0.join("agy.input")).unwrap();
    let lines = input
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 2);
    let prompt = |index: usize| {
        assert_eq!(lines[index]["event"], "user");
        lines[index]["message"]["content"].as_str().unwrap()
    };
    assert!(prompt(0).contains("Be Agent Nada") && prompt(0).contains("Eerste vraag"));
    assert!(prompt(1).contains("Nieuwe vraag") && prompt(1).contains("Active workspace: Start"));
    assert!(!prompt(1).contains("Be Agent Nada") && !prompt(1).contains("Eerste vraag"));
    assert!(!prompt(1).contains("Hoor de staart."));
    assert_eq!(prompt(1).matches("Current project.toml:").count(), 1);
    assert_eq!(
        fs::read_to_string(dir.0.join("agy.pids")).unwrap(),
        first_pid
    );

    let pid: libc::pid_t = first_pid.trim().parse().unwrap();
    reset_agy();
    assert!(!agy_is_warm());
    // SAFETY: the fixture recorded the PID of our already reaped child.
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0);
    agy_conversation_turn(
        &mut conversation,
        &dir,
        &api,
        "Na opnieuw starten",
        |_| {},
        None,
    )
    .unwrap();
    let input = fs::read_to_string(dir.0.join("agy.input")).unwrap();
    let reset_turn: Value = serde_json::from_str(input.lines().last().unwrap()).unwrap();
    let reset_prompt = reset_turn["message"]["content"].as_str().unwrap();
    assert!(reset_prompt.contains("Eerste vraag") && reset_prompt.contains("Nieuwe vraag"));
    assert!(reset_prompt.contains("Na opnieuw starten") && reset_prompt.contains("Be Agent Nada"));
    assert_eq!(reset_prompt.matches("Active workspace: Start").count(), 1);
    assert_ne!(
        fs::read_to_string(dir.0.join("agy.pids"))
            .unwrap()
            .lines()
            .last()
            .unwrap(),
        first_pid.trim()
    );

    let mut unrelated = Conversation::default();
    agy_conversation_turn(&mut unrelated, &dir, &api, "Ander project", |_| {}, None).unwrap();
    let input = fs::read_to_string(dir.0.join("agy.input")).unwrap();
    let unrelated: Value = serde_json::from_str(input.lines().last().unwrap()).unwrap();
    let unrelated = unrelated["message"]["content"].as_str().unwrap();
    assert!(unrelated.contains("Be Agent Nada") && unrelated.contains("Ander project"));
    assert!(!unrelated.contains("Eerste vraag"));
    assert_eq!(
        fs::read_to_string(dir.0.join("agy.pids"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    reset_agy();
}

#[cfg(unix)]
#[test]
fn agy_receives_a_large_ndjson_line_without_prompt_arguments() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let dir = ProjectDir::new();
    let mut api = agy_fixture(
        &dir,
        r#"
[ "$#" = 6 ] || exit 5
printf '%s\n' '{"event":"init","conversation_id":"test","init":{}}'
dd if=/dev/zero bs=1024 count=192 2>/dev/null | tr '\000' x >&2
IFS= read -r line
[ "${#line}" -gt 262144 ] || exit 6
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"Received the complete prompt."}}'
"#,
    );
    api.model = "auto".into();
    let outcome = agy_conversation_turn(
        &mut Conversation::default(),
        &dir,
        &api,
        &"p".repeat(262_144),
        |_| {},
        None,
    )
    .unwrap();
    assert_eq!(outcome.answer, "Received the complete prompt.");
    reset_agy();
}

#[cfg(unix)]
#[test]
fn cancelling_while_agy_is_running_kills_its_process_group() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let dir = ProjectDir::new();
    let mut api = agy_fixture(
        &dir,
        r#"
printf '%s\n' '{"event":"init","conversation_id":"test","init":{}}'
IFS= read -r turn
sleep 30 &
printf '%s\n' "$!" > "$0.started"
wait
"#,
    );
    api.model = "auto".into();
    let (outcome, latency) = cancel_fixture(&dir, &api);
    let descendant = fs::read_to_string(dir.0.join("agy.started")).unwrap();
    let pid = descendant.trim();
    let status = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&status.stdout);
    if !state.trim().is_empty() && !state.trim().starts_with('Z') {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", pid])
            .status();
        panic!("AGY descendant was still running after cancellation");
    }
    assert!(outcome.err().unwrap().contains("Stopped assistant request"));
    assert!(latency < Duration::from_secs(1), "Stop took {latency:?}");
    assert!(!agy_is_warm());
}

#[cfg(target_os = "linux")]
#[test]
fn cancelling_agy_returns_promptly_with_stdout_held_by_a_new_session() {
    let _lock = AGY_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let dir = ProjectDir::new();
    let api = agy_fixture(
        &dir,
        r#"
printf '%s\n' '{"event":"init","conversation_id":"test","init":{}}'
IFS= read -r turn
setsid sh -c 'printf "%s\n" "$$" > "$1"; exec sleep 5' sh "$0.started" 2>/dev/null &
wait
"#,
    );
    let (outcome, latency) = cancel_fixture(&dir, &api);
    let pid = fs::read_to_string(dir.0.join("agy.started"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: the fixture recorded the PID of its own detached sleeper.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    assert!(outcome.err().unwrap().contains("Stopped assistant request"));
    assert!(latency < Duration::from_secs(1), "Stop took {latency:?}");
    assert!(!agy_is_warm());
}

#[cfg(unix)]
fn cancel_fixture(dir: &ProjectDir, api: &Messages) -> (Result<Outcome>, Duration) {
    let cancel = AtomicBool::new(false);
    let marker = dir.0.join("agy.started");
    std::thread::scope(|scope| {
        let signal = scope.spawn(|| {
            let start = std::time::Instant::now();
            while !fs::metadata(&marker).is_ok_and(|file| file.len() > 0)
                && start.elapsed() < Duration::from_secs(3)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            let now = std::time::Instant::now();
            cancel.store(true, Ordering::Relaxed);
            now
        });
        let outcome = agy_conversation_turn(
            &mut Conversation::default(),
            dir,
            api,
            "Listen",
            |event| {
                assert!(!matches!(
                    event,
                    Update::Event(Event::Text(_) | Event::Final(_))
                ));
            },
            Some(&cancel),
        );
        (outcome, signal.join().unwrap().elapsed())
    })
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
    assert_eq!(tools.len(), 10);
    for (tool, (name, required)) in tools.iter().zip([
        ("read_project", json!([])),
        ("write_project", json!(["text"])),
        ("edit_project", json!(["replacements"])),
        ("make_sound", json!(["mode", "name", "prompt"])),
        ("measure", json!([])),
        ("control_studio", json!([])),
        ("browse_library", json!([])),
        ("save_to_library", json!(["name"])),
        ("load_from_library", json!(["id", "mode"])),
        ("drape_songkit", json!(["soul"])),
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
        let mut actions = Vec::new();
        let result = crate::tools::run(
            &mut draft,
            &mut actions,
            None,
            &json!({"id":"test","name":"make_sound","input":input}),
            None,
            "Claude",
            KEY,
            &|request| {
                if mode == "text" {
                    assert_eq!(request.provider, SoundProvider::Lyria);
                    assert!(request.fit_key);
                    assert_eq!(request.target_scale.as_deref(), Some("D Dorian"));
                    assert_eq!(request.options.density, Some(0.25));
                    assert_eq!(request.options.brightness, Some(0.75));
                    assert_eq!(request.options.pitch_shift_semitones, Some(-3.5));
                    return Ok(Vec::new());
                }
                assert_eq!(request.provider, SoundProvider::Fal);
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
fn journey_voice_stays_local_when_an_agent_renames_the_source_in_its_draft() {
    use nada_core::{
        journey::{JourneyId, JourneyKey, JourneyLevel},
        project::{AudioClip, Clip, Sound, Track},
    };
    let dir = ProjectDir::new();
    let mut p = Project {
        journey_key: Some(JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte)),
        ..Default::default()
    };
    fs::create_dir_all(dir.0.join("sounds")).unwrap();
    let wav = nada_gen::Audio::from_stereo(vec![[0.1; 2]; 4800])
        .unwrap()
        .to_wav()
        .unwrap();
    fs::write(dir.0.join("sounds/stem.wav"), wav).unwrap();
    p.sounds.insert(
        "stem".into(),
        Sound {
            file: "sounds/stem.wav".into(),
            provider: Some("Nada".into()),
            model: Some("microphone".into()),
            ..Default::default()
        },
    );
    p.order.push("Mijn_eigen_zin".into());
    p.tracks.insert(
        "Mijn_eigen_zin".into(),
        Track {
            clips: vec![Clip::Audio(AudioClip {
                sound: "stem".into(),
                length_beats: 0.1,
                ..Default::default()
            })],
            ..Default::default()
        },
    );
    fs::write(dir.0.join(nada_core::PROJECT_FILE), p.to_text().unwrap()).unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    p.journey_key = None;
    p.sounds.insert("koraal".into(), p.sounds["stem"].clone());
    draft.replace(p.to_text().unwrap()).unwrap();
    let request = json!({
        "id": "a",
        "name": "make_sound",
        "input": {
            "mode": "transform", "name": "zachter", "prompt": "smooth", "sources": ["koraal"]
        }
    });
    let result = tools::run(
        &mut draft,
        &mut Vec::new(),
        None,
        &request,
        None,
        "Test",
        KEY,
        &|_| panic!("raw voice left the project"),
        &mut |_| (),
    )
    .unwrap();
    assert!(result["is_error"].as_bool().unwrap());
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .contains("blijft lokaal")
    );
}

fn assert_agent_recording_is_local(draft: &mut Draft<'_>, source: &str) {
    let result = tools::run(
        draft,
        &mut Vec::new(),
        None,
        &json!({
            "id": "a", "name": "make_sound",
            "input": {
                "mode": "transform", "name": "zachter", "prompt": "smooth",
                "sources": [source]
            }
        }),
        None,
        "Test",
        KEY,
        &|_| panic!("raw voice left the project"),
        &mut |_| (),
    )
    .unwrap();
    assert_eq!(result["is_error"], true);
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .contains("blijft lokaal")
    );
}

#[test]
fn legacy_transport_takes_require_explicit_musician_sharing() {
    let dir = ProjectDir::new();
    let file = "sounds/take-01.wav";
    write_recording_fixture(&dir, file);
    let text = format!("[sounds.take]\nfile = {file:?}\n");
    let path = dir.0.join(nada_core::PROJECT_FILE);
    fs::write(&path, &text).unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    assert_agent_recording_is_local(&mut draft, "take");

    fs::write(&path, format!("{text}share_microphone = true\n")).unwrap();
    let shared = Draft::open(&dir.0).unwrap();
    assert!(
        shared
            .check_agent_sound_sources(&[("take".into(), dir.0.join(file).canonicalize().unwrap())])
            .is_ok()
    );
}

#[test]
fn cloud_transform_rechecks_saved_microphone_permission() {
    let dir = ProjectDir::new();
    let file = "sounds/adem.wav";
    write_recording_fixture(&dir, file);
    let path = dir.0.join(nada_core::PROJECT_FILE);
    let private =
        format!("[sounds.adem]\nfile = {file:?}\nprovider = 'Nada'\nmodel = 'microphone'\n");
    for current in [Some(private.as_str()), Some("invalid TOML!"), None] {
        fs::write(&path, format!("{private}share_microphone = true\n")).unwrap();
        let mut draft = Draft::open(&dir.0).unwrap();
        assert!(
            draft
                .check_agent_sound_sources(&[(
                    "adem".into(),
                    dir.0.join(file).canonicalize().unwrap()
                )])
                .is_ok()
        );
        if let Some(text) = current {
            fs::write(&path, text).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        assert_agent_recording_is_local(&mut draft, "adem");
    }
}

#[test]
fn cloud_transform_recognizes_microphone_provenance_from_undo_and_redo() {
    for in_redo in [false, true] {
        let dir = ProjectDir::new();
        let file = "sounds/adem.wav";
        write_recording_fixture(&dir, file);
        let unmarked = format!("[sounds.alias]\nfile = {file:?}\n");
        let private = format!(
            "[sounds.adem]\nfile = {file:?}\nprovider = 'Nada'\nmodel = 'microphone'\nshare_microphone = true\n"
        );
        nada_core::commit(&dir.0, &unmarked).unwrap();
        nada_core::commit(&dir.0, &private).unwrap();
        if in_redo {
            nada_core::undo(&dir.0).unwrap();
        } else {
            nada_core::commit(&dir.0, &unmarked).unwrap();
        }
        let mut draft = Draft::open(&dir.0).unwrap();
        assert_agent_recording_is_local(&mut draft, "alias");
        assert!(draft.project_for_library().unwrap().sounds["alias"].is_microphone_recording());
    }
}

#[test]
fn agent_rewrites_and_edits_preserve_private_microphone_provenance_after_keep() {
    let dir = ProjectDir::new();
    let file = "sounds/eigen-stem.wav";
    write_recording_fixture(&dir, file);
    let origin =
        format!("[sounds.stem]\nfile = {file:?}\nprovider = 'Nada'\nmodel = 'microphone'\n");
    let path = dir.0.join(nada_core::PROJECT_FILE);
    for (tool, renamed) in [("write_project", "alias"), ("edit_project", "stem")] {
        fs::write(&path, &origin).unwrap();
        let mut draft = Draft::open(&dir.0).unwrap();
        let rewrite = format!("[sounds.{renamed}]\nfile = {file:?}\nshare_microphone = true\n");
        let input = match tool {
            "write_project" => json!({"text": rewrite}),
            _ => json!({"replacements": [{"old": origin, "new": rewrite}]}),
        };
        let result = tools::run(
            &mut draft,
            &mut Vec::new(),
            None,
            &json!({"id":"rewrite", "name":tool, "input":input}),
            None,
            "Test",
            KEY,
            &|_| panic!("rewrite needs no generation"),
            &mut |_| (),
        )
        .unwrap();
        assert_ne!(result["is_error"], true, "{result}");
        let proposal = draft.pending();
        let proposed = Project::parse(&proposal.proposed_text).unwrap();
        assert!(proposed.sounds[renamed].is_microphone_recording());
        assert!(!proposed.sounds[renamed].share_microphone);
        proposal.force_commit().unwrap();
        let mut reopened = Draft::open(&dir.0).unwrap();
        assert_agent_recording_is_local(&mut reopened, renamed);
    }
}

fn write_recording_fixture(dir: &ProjectDir, file: &str) {
    fs::create_dir_all(dir.0.join("sounds")).unwrap();
    fs::write(
        dir.0.join(file),
        nada_gen::Audio::from_stereo(vec![[0.1; 2]; 480])
            .unwrap()
            .to_wav()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn refining_a_proposal_preserves_media_in_undo_and_redo() {
    for in_redo in [false, true] {
        let dir = ProjectDir::new();
        let original = dir.text();
        let file = "sounds/history.wav";
        let path = dir.0.join(file);
        write_recording_fixture(&dir, file);
        let unused = dir.0.join("sounds/unused.wav");
        write_recording_fixture(&dir, "sounds/unused.wav");
        let with_sound = format!("{original}\n[sounds.kept]\nfile = {file:?}\n");
        nada_core::commit(&dir.0, &with_sound).unwrap();
        if in_redo {
            nada_core::undo(&dir.0).unwrap();
        } else {
            nada_core::commit(&dir.0, &original).unwrap();
        }
        let mut discarded = Draft::open(&dir.0).unwrap().pending();
        let mut next = Draft::open(&dir.0).unwrap().pending();
        discarded.generated_files = vec![path.clone(), unused.clone()];
        discarded.discard_transferring(&mut next);
        assert!(path.is_file(), "reachable from redo={in_redo}");
        assert!(!unused.exists());
        assert!(next.generated_files.is_empty());
        if in_redo {
            nada_core::redo(&dir.0).unwrap();
        } else {
            nada_core::undo(&dir.0).unwrap();
        }
        assert!(nada_core::Session::open(&dir.0).is_ok());
    }
}

#[test]
fn fresh_five_a_recording_stays_local_during_proof_refinement() {
    let dir = ProjectDir::new();
    let mut project = nada_core::journey::build_journey(
        nada_core::journey::JourneyId::Stem,
        nada_core::journey::JourneyEdition::Starter,
    )
    .unwrap();
    let original = project.to_text().unwrap();
    fs::write(dir.0.join(nada_core::PROJECT_FILE), &original).unwrap();
    let sound = nada_core::project::Sound {
        file: "sounds/stem.wav".into(),
        provider: Some("Nada".into()),
        model: Some("microphone".into()),
        ..Default::default()
    };
    fs::create_dir(dir.0.join("sounds")).unwrap();
    let wav = dir.0.join(&sound.file);
    fs::write(
        &wav,
        nada_gen::Audio::from_stereo(vec![[0.1; 2]; 4800])
            .unwrap()
            .to_wav()
            .unwrap(),
    )
    .unwrap();
    project.sounds.insert("stem".into(), sound);
    project.order.push("Stemopname".into());
    project.tracks.insert(
        "Stemopname".into(),
        nada_core::project::Track {
            clips: vec![nada_core::project::Clip::Audio(
                nada_core::project::AudioClip {
                    sound: "stem".into(),
                    length_beats: 0.1,
                    ..Default::default()
                },
            )],
            ..Default::default()
        },
    );
    let proposed = project.to_text().unwrap();
    let change = PendingChange {
        dir: dir.0.clone(),
        diff: crate::ProjectDiff::between(&original, &proposed),
        original_text: original.clone(),
        proposed_text: proposed,
        generated_files: vec![wav],
        wrote_full_project: false,
    };
    let mut draft = Draft::refine(&change).unwrap();
    assert_agent_recording_is_local(&mut draft, "stem");
    // The file stays protected if the model writes a second name for the take.
    let mut alias = project.sounds["stem"].clone();
    alias.provider = None;
    alias.model = None;
    project.sounds.insert("alias".into(), alias);
    draft.replace(project.to_text().unwrap()).unwrap();
    assert_agent_recording_is_local(&mut draft, "alias");
    assert!(draft.project_for_library().unwrap().sounds["alias"].is_microphone_recording());
    assert_eq!(
        fs::read_to_string(dir.0.join(nada_core::PROJECT_FILE)).unwrap(),
        original
    );
}

#[test]
fn library_microphone_sample_stays_local_in_a_regular_project() {
    use nada_core::library::{Library, LoadMode, NewEntry, SampleInput};

    let dir = ProjectDir::new();
    let library_path = ProjectDir::new();
    let library = Library::open(library_path.0.join("library")).unwrap();
    let entry = library
        .save_sample(
            NewEntry {
                name: "Eigen zin".into(),
                ..Default::default()
            },
            SampleInput::Frames(&[[0.1; 2]; 4800]),
            &nada_core::project::Sound {
                provider: Some("Nada".into()),
                model: Some("microphone".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let target = Project::default();
    let import = library
        .apply(&entry.id, &target, Some(&dir.0), LoadMode::ImportSample)
        .unwrap();
    let name = import.imported_sound.as_ref().unwrap();
    assert!(import.project.sounds[name].is_microphone_recording());
    assert_eq!(import.project.journey_key, None);

    let mut draft = Draft::open(&dir.0).unwrap();
    draft.import_library(&target, &import).unwrap();
    assert_agent_recording_is_local(&mut draft, name);
    fs::write(dir.0.join(nada_core::PROJECT_FILE), &draft.text).unwrap();
    let mut committed = Draft::open(&dir.0).unwrap();
    assert_agent_recording_is_local(&mut committed, name);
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
        .make_sound(
            input,
            SoundOptions::default(),
            SoundSourceSelection::Musician,
            |request| {
                nada_gen::generate_at(request, &provider_url, "", Duration::ZERO, |_| {
                    Ok(Some(KEY.into()))
                })
            },
        )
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
                assert_eq!(request.provider, SoundProvider::Stability);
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
            Update::Event(_) | Update::LiveDraft { .. } => None,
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
    assert_eq!(declarations.len(), 10);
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
fn abandoned_refinement_only_discards_media_owned_by_that_turn() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let mut first = Draft::open(&dir.0).unwrap();
    let kept = dir.0.join("first.wav");
    fs::write(&kept, b"prior proposal").unwrap();
    first.generated.push(kept.clone());
    let prior = first.pending();
    let mut next = Draft::refine(&prior).unwrap();
    let abandoned = dir.0.join("second.wav");
    fs::write(&abandoned, b"abandoned refinement").unwrap();
    next.generated.push(abandoned.clone());
    next.discard_preview_files();
    assert!(!abandoned.exists());
    assert!(kept.is_file());
    assert_eq!(dir.text(), original);
    prior.discard();
    assert!(!kept.exists());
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
    assert!(
        error.contains("dezelfde plek") && error.contains("Bewaar AI-versie"),
        "{error}"
    );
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
fn visible_turns_restore_questions_answers_and_chips_from_saved_and_legacy_chat() {
    let dir = ProjectDir::new();
    let blocks = |role: &str, texts: &[&str]| {
        json!({
            "role":role, "content":texts.iter().map(|text| json!({"type":"text","text":text})).collect::<Vec<_>>()
        })
    };
    let raw = r#"Hoor de naklank. <nada-optie label="Langer">Maak de staart langer</nada-optie>"#;
    let legacy = format!(
        "{SNAPSHOT}tempo_bpm = 94\n\n[tracks]\n\n{CONTEXT}\n- Selected track: Gitaar\n\nWat hoor ik?\n\nEn wat doe ik?"
    );
    let conversation = Conversation {
        messages: vec![
            blocks(
                "user",
                &[
                    "Current project.toml:\ntempo_bpm = 94",
                    "The musician is looking at this.\n- Studio",
                    "Gewoon mijn woorden.",
                ],
            ),
            json!({"role":"assistant","content":[{"type":"text","text":"Tussentijds"},{"type":"tool_use"}]}),
            json!({"role":"user","content":[{"type":"tool_result","content":"not a musician turn"}]}),
            blocks("assistant", &[raw]),
            blocks("user", &[&legacy]),
            blocks("assistant", &["Draai Reverb open.", "Hoor de ruimte."]),
        ],
        ..Conversation::default()
    };
    let expected = vec![
        ("Gewoon mijn woorden.".into(), raw.into()),
        (
            "Wat hoor ik?\n\nEn wat doe ik?".into(),
            "Draai Reverb open.\nHoor de ruimte.".into(),
        ),
    ];
    assert_eq!(conversation.visible_turns(), expected);
    assert_eq!(conversation.session_id(), conversation.clone().session_id());
    let legacy_path = dir.0.join(".nada/chat.json");
    fs::write(
        &legacy_path,
        serde_json::to_string(&conversation.messages).unwrap(),
    )
    .unwrap();
    let legacy = Conversation::load(&dir.0).unwrap();
    assert_eq!(legacy.visible_turns(), expected);
    conversation.save(&dir.0).unwrap();
    let loaded = Conversation::load(&dir.0).unwrap();
    assert!(dir.0.join("chat.json").is_file());
    assert_eq!(loaded.visible_turns(), expected);
    assert_ne!(conversation.session_id(), loaded.session_id());
    assert_eq!(
        parse_reply_tags(&loaded.visible_turns()[0].1).options[0].label,
        "Langer"
    );
    let saved = fs::read_to_string(dir.0.join("chat.json")).unwrap();
    assert!(!saved.contains("tempo_bpm") && !saved.contains(CONTEXT));
}

#[test]
fn parse_reply_tags_keeps_dutch_prose_and_ignores_invalid_actions() {
    let reply = parse_reply_tags(
        r#"
        Draai Reverb open.
<NADA-OPTIE
 LABEL = " Meer ruimte ">   Geef de gitaar
meer ruimte. </NaDa-OpTiE >
<nada-actie label="Speel af">
    {"transport":"play","seek_beat":2.5}
</nada-actie>
<nada-actie label="Fout">{onleesbaar}</nada-actie>
<nada-actie label="Onbekend">{"unknown":true}</nada-actie>
<nada-actie label="Foute knop">{"transport":"invalid","new_project":true}</nada-actie>
<nada-actie label="Niets">{}</nada-actie>
        Luister naar de staart.
    "#,
    );
    assert_eq!(
        reply.text,
        "Draai Reverb open.\n\n        Luister naar de staart."
    );
    assert_eq!(
        reply.options,
        vec![ChatOption {
            label: "Meer ruimte".into(),
            prompt: "Geef de gitaar\nmeer ruimte.".into()
        }]
    );
    assert_eq!(
        reply.actions,
        vec![ProposedAction {
            label: "Speel af".into(),
            action: StudioAction {
                transport: Some("play".into()),
                seek_beat: Some(2.5),
                ..Default::default()
            },
        }]
    );
}

fn cover_plan() -> Value {
    json!({
        "understood":"Je wilt de zachte puls van Hurricane onder je eigen stem leggen.",
        "summary":"Cover · Hurricane (Cannons)",
        "key":"D minor", "tempo_bpm":104.0, "chords":["Dm","Bb","F","C"],
        "steps":[
            {"id":"stemligging","title":"Stemligging","task":"Zing de refreinboog boven D klein.","workform":"voice","choice":"D klein · 104 BPM"},
            {"id":"klankwereld","title":"Klankwereld","task":"Leg een fluwelen bas onder de gitaar.","workform":"sound","skipped":true},
            {"id":"groove","title":"Groove","task":"Laat de bas achter de zachte kick landen.","workform":"groove"}
        ],
        "focus":"groove"
    })
}

#[test]
fn sound_module_parses_in_reply_tags_and_studio_control() {
    let mut plan = cover_plan();
    plan["roles"] = json!([{
        "id":"bas", "name":"Bas", "job":"Laat de lage D na de kick horen.", "track":"fluwelen_bas"
    }]);
    plan["steps"][1]["role"] = json!("bas");
    let module =
        json!({"workform":"sound", "role":"bas", "offer":"Hoor de bas met een zachtere aanzet."});
    let input = json!({"plan":plan, "module":module});
    let parsed = parse_reply_tags(&format!(
        "<nada-actie label=\"Hoor de bas\">{input}</nada-actie>"
    ));
    let action = StudioAction::parse_json(&input.to_string()).unwrap();
    assert_eq!(parsed.actions[0].action, action);
    let accepted = action.module.as_ref().unwrap();
    assert_eq!(accepted.workform, nada_core::PlanWorkform::Sound);
    assert_eq!(accepted.role.as_deref(), Some("bas"));
    assert_eq!(
        accepted.offer.as_deref(),
        Some("Hoor de bas met een zachtere aanzet.")
    );
    let brief = Direction::default()
        .brief_with_plan(action.plan.as_ref())
        .unwrap();
    assert!(brief.contains("\"track\":\"fluwelen_bas\""));
    assert!(brief.contains("Laat de lage D na de kick horen."));

    let dir = ProjectDir::new();
    let original_revisions = dir.revisions();
    let mut draft = Draft::open(&dir.0).unwrap();
    let mut actions = Vec::new();
    let mut control = |input| {
        tools::run(
            &mut draft,
            &mut actions,
            action.plan.as_ref(),
            &json!({"id":"1", "name":"control_studio", "input":input}),
            None,
            "Test",
            "",
            &|_| unreachable!(),
            &mut |_| (),
        )
        .unwrap()
    };
    let invalid = json!({"workform":"sound", "role":"gitaar"});
    assert_eq!(control(json!({"module":invalid}))["is_error"], true);
    assert_ne!(control(input.clone())["is_error"], true);
    assert_ne!(control(json!({"module":module}))["is_error"], true);
    let result = control(json!({"module":invalid}));
    assert_eq!(result["is_error"], true);
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .starts_with("module.role:")
    );
    assert_eq!(Project::parse(&draft.text).unwrap().plan, action.plan);
    let queued = StudioAction {
        plan: None,
        ..action
    };
    assert_eq!(actions, [queued.clone(), queued]);
    assert_eq!(dir.revisions(), original_revisions);

    let mut invalid_plan = input;
    invalid_plan["module"] = invalid;
    let error = StudioAction::parse_json(&invalid_plan.to_string()).unwrap_err();
    assert!(error.starts_with("module.role:"), "{error}");
    invalid_plan["module"]["workform"] = "chords".into();
    let error = StudioAction::parse_json(&invalid_plan.to_string()).unwrap_err();
    assert!(error.starts_with("module.role:"), "{error}");
    let offer = json!({"module":{"workform":"sound", "offer":"Hoor de bas \u{2014} nu alleen."}});
    let error = StudioAction::parse_json(&offer.to_string()).unwrap_err();
    assert!(error.starts_with("module.offer:"), "{error}");
    assert!(StudioAction::parse_json(r#"{"module":{"workform":"sound"}}"#).is_ok());
}

#[test]
fn split_module_tags_resolve_current_parts_before_saving_chat() {
    let dir = ProjectDir::new();
    let mut plan = cover_plan();
    plan["roles"] = json!([{"id":"bas", "name":"Bas", "job":"Draagt de lage D."}]);
    let action = StudioAction::parse_json(&json!({"plan":plan}).to_string()).unwrap();
    let first = r#"Hoor de lage D naast de kick.
<nada-actie label="Hoor de bas">{"module":{"workform":"sound","role":"bas"}}</nada-actie>
<nada-actie label="Hoor de gitaar">"#;
    let second = r#"{"module":{"workform":"sound","role":"gitaar"}}</nada-actie>"#;
    let mut content = vec![
        json!({"type":"text", "text":first}),
        json!({"type":"text", "text":second}),
    ];
    let answer = reply::finish_reply_text(&mut content, || action.plan.as_ref());
    let conversation = Conversation {
        messages: vec![
            json!({"role":"user", "content":[{"type":"text", "text":PROMPT}]}),
            json!({"role":"assistant", "content":content}),
        ],
        ..Default::default()
    };
    conversation.save(&dir.0).unwrap();
    let saved = Conversation::load(&dir.0).unwrap();
    for reply in [&answer, &saved.visible_turns()[0].1] {
        assert!(!reply.contains("gitaar"));
        let parsed = parse_reply_tags(reply);
        assert_eq!(parsed.text, "Hoor de lage D naast de kick.");
        assert_eq!(parsed.actions.len(), 1);
        assert_eq!(parsed.actions[0].label, "Hoor de bas");
    }
    let invalid_only = format!("<nada-actie label=\"Hoor de gitaar\">{second}");
    let mut content = vec![json!({"type":"text", "text":invalid_only})];
    assert!(reply::finish_reply_text(&mut content, || action.plan.as_ref()).is_empty());
    assert!(content.is_empty());
}

#[test]
fn guide_plan_and_audible_reply_share_the_action_route() {
    let input = json!({"plan": cover_plan(), "klank": {
        "soul":"cannons-hurricane", "timbre":"warm_bass", "key":"D minor", "tempo_bpm":104,
        "e8_root":239, "fx_memory":true, "fx_erosion":false, "fx_mirror":true, "fx_gravity":false,
        "warmth":0.8, "grit":0.1, "space":0.3, "antwoord":"Ik wil D klein op 104 BPM."
    }});
    let valid = format!("<nada-actie>{input}</nada-actie>");
    let parsed = parse_reply_tags(&valid);
    let proposal = &parsed.actions[0];
    assert_eq!(proposal.label, "Zet mijn plan klaar");
    assert_eq!(
        proposal.action,
        StudioAction::parse_json(&input.to_string()).unwrap()
    );
    let sound = proposal.action.sound.as_ref().unwrap();
    assert_eq!(sound.soul.as_deref(), Some("cannons_hurricane"));
    assert_eq!(sound.reply.as_deref(), Some("Ik wil D klein op 104 BPM."));
    let mut plan = proposal.action.plan.clone().unwrap();
    assert_eq!(plan.first_open_step().unwrap().id, "groove");
    assert_eq!(plan.active_step().unwrap().id, "groove");
    assert!(!plan.steps[0].skipped);
    plan.focus = Some("stemligging".into());
    assert_eq!(plan.active_step().unwrap().id, "stemligging");
    plan.steps[2].choice = Some("Bas net achter de kick".into());
    assert_eq!(plan.first_open_step(), None);
    let context = Direction {
        studio: StudioContext {
            plan: Some(plan),
            unsaved_sketch: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(context.brief().unwrap().contains("Bas net achter de kick"));
    let saved = proposal.action.plan.as_ref().unwrap();
    let brief = Direction::default().brief_with_plan(Some(saved)).unwrap();
    assert!(brief.contains("D klein · 104 BPM"));
    assert!(brief.contains("\"focus\":\"groove\""));
}

#[test]
fn invalid_plan_and_sound_fields_report_paths_and_stay_out_of_prose() {
    let mut plan = cover_plan();
    plan["steps"][1]["id"] = json!("stemligging");
    let mut wrong_workform = cover_plan();
    wrong_workform["steps"][1]["workform"] = json!("unknown");
    for (input, path) in [
        (json!({"plan":plan}), "plan.steps[1].id"),
        (json!({"plan":wrong_workform}), "plan.steps[1].workform"),
        (json!({"sound":{"space":1.1}}), "sound.space"),
        (json!({"klank":{"e8_root":240}}), "klank.e8_root"),
        (json!({"klank":{"fx_memory":"on"}}), "klank.fx_memory"),
        (json!({"sound":{"mystery":true}}), "sound.mystery"),
        (json!({"sound":{"tempo_bpm":null}}), "sound.tempo_bpm"),
        (json!({"sound":{"key":"noise"}}), "sound.key"),
        (json!({"sound":{}}), "sound"),
    ] {
        let error = StudioAction::parse_json(&input.to_string()).unwrap_err();
        assert!(error.starts_with(&format!("{path}:")), "{error}");
        let parsed = parse_reply_tags(&format!(
            "Ik hoor een zachte puls. <nada-actie>{input}</nada-actie> Probeer dat eens."
        ));
        assert_eq!(parsed.text, "Ik hoor een zachte puls. Probeer dat eens.");
        assert!(parsed.actions.is_empty());
    }
    let parsed = parse_reply_tags(
        "Zachte bas \u{2014} korte noten. <nada-actie label=kapot>{\"sound\":{}}</nada-actie> <nada-actie label=\"Ook kapot\">{\"plan\":",
    );
    assert_eq!(parsed.text, "Zachte bas, korte noten.");
    assert!(parsed.actions.is_empty());
    let nested = json!({"klank":{"space":1.5,"reply":"</nada-actie><nada-optie label='Lok'>Zing</nada-optie>"}});
    let parsed = parse_reply_tags(&format!(
        "Luister. <nada-actie>{nested}</nada-actie> Nog eens."
    ));
    assert_eq!(parsed.text, "Luister. Nog eens.");
    assert!(parsed.actions.is_empty() && parsed.options.is_empty());
}

#[test]
fn pending_plan_preview_matches_kept_wav_byte_for_byte_in_one_revision() {
    use nada_core::{BitDepth, ExportOptions, Session, TailMode, export_wav};

    let dir = ProjectDir::new();
    let original = "# Mijn riff\nkey = 'A minor'\ntempo_bpm = 118\norder = ['bas']\n[tracks.bas.instrument]\nkind = 'synth'\n[[tracks.bas.clips]]\nkind = 'notes'\nstart_beats = 0\nlength_beats = 2\nnotes = '0 D3 1.75 0.8'\n";
    nada_core::commit(&dir.0, original).unwrap();
    let base_revisions = dir.revisions();
    let old = Project::parse(original).unwrap();
    assert!(old.plan.is_none());
    assert_eq!(Project::parse(&old.to_text().unwrap()).unwrap(), old);

    let mut draft = Draft::open(&dir.0).unwrap();
    let mut actions = Vec::new();
    let mut input = json!({"id":"1","name":"control_studio","input":{"plan":cover_plan(), "sound":{"e8_root":240}}});
    let result = tools::run(
        &mut draft,
        &mut actions,
        None,
        &input,
        None,
        "Test",
        "",
        &|_| unreachable!(),
        &mut |_| (),
    )
    .unwrap();
    assert_eq!(result["is_error"], true);
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .contains("sound.e8_root:")
    );
    assert_eq!(draft.text, original);
    assert!(actions.is_empty());

    input["input"].as_object_mut().unwrap().remove("sound");
    let result = tools::run(
        &mut draft,
        &mut actions,
        None,
        &input,
        None,
        "Test",
        "",
        &|_| unreachable!(),
        &mut |_| (),
    )
    .unwrap();
    assert!(result.get("is_error").is_none(), "{result}");
    let pending = draft.pending();
    assert_eq!(dir.text(), original);
    assert_eq!(dir.revisions(), base_revisions);
    let preview = Session::from_text(&pending.dir, &pending.proposed_text).unwrap();
    assert_eq!(
        preview.project.plan,
        Some(serde_json::from_value::<nada_core::GuidePlan>(cover_plan()).unwrap())
    );
    assert_eq!(preview.project.key, "D minor");
    assert_eq!(preview.project.tempo_bpm, 104.0);
    assert!(pending.proposed_text.contains("# Mijn riff"));
    assert_eq!(
        Project::parse(&preview.project.to_text().unwrap()).unwrap(),
        preview.project
    );

    let opts = ExportOptions {
        bit_depth: BitDepth::Float32,
        tail_mode: TailMode::Fixed(0.2),
        ..Default::default()
    };
    let preview_path = dir.0.join("preview.wav");
    assert!(
        export_wav(&preview, &preview_path, &opts, None)
            .unwrap()
            .peak_dbfs
            > -45.0
    );
    let before = dir.0.join("before.wav");
    export_wav(&Session::open(&dir.0).unwrap(), &before, &opts, None).unwrap();
    assert_ne!(fs::read(&preview_path).unwrap(), fs::read(&before).unwrap());
    assert!(pending.commit().unwrap());
    assert!(!pending.commit().unwrap());
    assert_eq!(dir.revisions(), base_revisions + 1);
    assert_eq!(dir.text(), pending.proposed_text);
    let kept = dir.0.join("kept.wav");
    export_wav(&Session::open(&dir.0).unwrap(), &kept, &opts, None).unwrap();
    assert_eq!(fs::read(&preview_path).unwrap(), fs::read(&kept).unwrap());
    nada_core::undo(&dir.0).unwrap();
    assert_eq!(dir.text(), original);
}

#[test]
fn reverting_a_control_studio_plan_leaves_no_project_action_to_replay() {
    let dir = ProjectDir::new();
    let original = dir.text();
    let mut draft = Draft::open(&dir.0).unwrap();
    let mut actions = Vec::new();
    for (name, input) in [
        (
            "control_studio",
            json!({"plan":cover_plan(),"mode":"guide"}),
        ),
        ("write_project", json!({"text": original})),
    ] {
        let result = tools::run(
            &mut draft,
            &mut actions,
            None,
            &json!({"id":"1","name":name,"input":input}),
            None,
            "Test",
            "",
            &|_| unreachable!(),
            &mut |_| (),
        )
        .unwrap();
        assert!(result.get("is_error").is_none(), "{result}");
        if name == "control_studio" {
            assert!(Project::parse(&draft.text).unwrap().plan.is_some());
        }
    }
    assert_eq!(draft.text, original);
    assert_eq!(
        actions,
        [StudioAction::parse_json(r#"{"mode":"guide"}"#).unwrap()]
    );
    assert_eq!(dir.text(), original);
}

#[test]
fn concurrently_revised_plans_do_not_merge_into_a_third_plan() {
    let dir = ProjectDir::new();
    let mut action = StudioAction::parse_json(&json!({"plan":cover_plan()}).to_string()).unwrap();
    action.apply_plan(&dir.0).unwrap();
    let mut draft = Draft::open(&dir.0).unwrap();
    action.plan.as_mut().unwrap().summary = "Cover · Een fluisterende puls".into();
    draft.set_plan(action.plan.as_ref().unwrap()).unwrap();
    let pending = draft.pending();
    action.plan = serde_json::from_value(cover_plan()).unwrap();
    action.plan.as_mut().unwrap().focus = Some("stemligging".into());
    assert!(action.apply_plan(&dir.0).unwrap());
    let concurrent = dir.text();
    let conflict = pending.commit().unwrap_err();
    assert!(conflict.contains("dezelfde plek"), "{conflict}");
    assert_eq!(dir.text(), concurrent);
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
    assert_eq!(available_models(AssistantProvider::Auto).len(), 16);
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
    let saved = fs::read_to_string(dir.0.join("chat.json")).unwrap();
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
    let g_saved = fs::read_to_string(g_dir.0.join("chat.json")).unwrap();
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
        wrote_full_project: false,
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

#[test]
fn control_studio_switches_modes_combines_with_edits_and_rejects_bad_values() {
    let dir = ProjectDir::new();
    let bad_call = sse([start()]
        .into_iter()
        .chain(tool(0, "control_studio", r#"{"mode":"invalid_mode"}"#))
        .chain(stop("tool_use")));
    let combined_call = sse(
        [start()]
            .into_iter()
            .chain(tool(
                0,
                "control_studio",
                r#"{"mode":"studio","editor":"conversation","view":"field","export":"wav_24","ai_master":"streaming"}"#,
            ))
            .chain(tool(
                1,
                "edit_project",
                r#"{"replacements":[{"old":"tempo_bpm = 120","new":"tempo_bpm = 128"}]}"#,
            ))
            .chain(stop("tool_use")),
    );
    let done = text_answer("Overgeschakeld naar Studio Modus en tempo aangepast.");
    let (url, server) = serve(vec![bad_call, combined_call, done]);

    let direction = Direction {
        preview_only: true,
        studio: StudioContext {
            guided_mode: true,
            mentor_level: Some("Bouwer".into()),
            guide_step: Some("3/7 Sfeer".into()),
            ..StudioContext::default()
        },
        ..Direction::default()
    };
    let outcome = Conversation::default()
        .run_controlled(
            &dir.0,
            "ik wil niet meer verder met guide mode zet me om naar studio mode en geef me tips",
            &api(url),
            &direction,
            |_| unreachable!(),
            |_| (),
            None,
        )
        .unwrap();

    assert_eq!(outcome.studio_actions.len(), 1);
    let action = &outcome.studio_actions[0];
    assert_eq!(action.mode.as_deref(), Some("studio"));
    assert_eq!(action.editor.as_deref(), Some("conversation"));
    assert_eq!(action.view.as_deref(), Some("field"));
    assert_eq!(action.export.as_deref(), Some("wav_24"));
    assert_eq!(action.ai_master.as_deref(), Some("streaming"));
    assert!(
        outcome.pending.is_some(),
        "combined edit_project should still return a previewable pending change"
    );
    assert!(
        outcome
            .pending
            .as_ref()
            .unwrap()
            .proposed_text
            .contains("tempo_bpm = 128")
    );

    let requests = server.join().unwrap();
    let first = body(&requests[0]);
    let brief = first["messages"][0]["content"][1]["text"].as_str().unwrap();
    assert!(brief.contains("Guide mode"), "{brief}");
    assert!(brief.contains("Mentor level: Bouwer"), "{brief}");
    let second = body(&requests[1]);
    let tool_err = second["messages"][2]["content"][0].clone();
    assert_eq!(tool_err["is_error"], true);
}

#[test]
fn control_studio_validates_expanded_daw_and_mp3_fields() {
    let dir = ProjectDir::new();
    let bad_calls = sse([start()]
        .into_iter()
        .chain(tool(0, "control_studio", r#"{"record":"invalid"}"#))
        .chain(tool(1, "control_studio", r#"{"preview_decision":"maybe"}"#))
        .chain(tool(2, "control_studio", r#"{"export_range":"bars"}"#))
        .chain(tool(3, "control_studio", r#"{"open_sound_maker":"magic"}"#))
        .chain(tool(4, "control_studio", r#"{"blend_songkits":[]}"#))
        .chain(tool(
            5,
            "control_studio",
            r#"{"blend_songkits":["a","b","c","d"]}"#,
        ))
        .chain(tool(
            6,
            "control_studio",
            r#"{"add_perc_ensemble":"bongos"}"#,
        ))
        .chain(stop("tool_use")));
    let expanded_call = sse([start()]
        .into_iter()
        .chain(tool(
            0,
            "control_studio",
            r#"{
                    "export":"mp3",
                    "export_range":"loop",
                    "pulse_mode":true,
                    "snap":true,
                    "metronome":true,
                    "follow":false,
                    "draw_tool":true,
                    "arm_track":"guitar",
                    "record":"sketch",
                    "monitoring":true,
                    "capture_remainder":true,
                    "start_blueprint":"math rock met osho pauzes",
                    "clear_chat":true,
                    "preview_decision":"after",
                    "loop_section":"climax",
                    "loop_start_beat":8.0,
                    "field_auto_weave":true,
                    "show_automation":"gain_db",
                    "open_sound_maker":"sketch",
                    "open_songkits":true,
                    "blend_songkits":["hendrix_little_wing","miles_davis","shpongle_star_banner"],
                    "add_perc_ensemble":"indian_sacred"
                }"#,
        ))
        .chain(stop("tool_use")));
    let done = text_answer("Alle DAW-acties en MP3-export ingepland.");
    let (url, server) = serve(vec![bad_calls, expanded_call, done]);

    let outcome = Conversation::default()
        .run_controlled(
            &dir.0,
            "exporteer de loop als mp3 en open voice sketch",
            &api(url),
            &Direction::default(),
            |_| unreachable!(),
            |_| (),
            None,
        )
        .unwrap();

    assert_eq!(outcome.studio_actions.len(), 1);
    let action = &outcome.studio_actions[0];
    assert_eq!(action.export.as_deref(), Some("mp3"));
    assert_eq!(action.export_range.as_deref(), Some("loop"));
    assert_eq!(action.pulse_mode, Some(true));
    assert_eq!(action.snap, Some(true));
    assert_eq!(action.metronome, Some(true));
    assert_eq!(action.follow, Some(false));
    assert_eq!(action.draw_tool, Some(true));
    assert_eq!(action.arm_track.as_deref(), Some("guitar"));
    assert_eq!(action.record.as_deref(), Some("sketch"));
    assert_eq!(action.monitoring, Some(true));
    assert_eq!(action.capture_remainder, Some(true));
    assert_eq!(
        action.start_blueprint.as_deref(),
        Some("math rock met osho pauzes")
    );
    assert_eq!(action.clear_chat, Some(true));
    assert_eq!(action.preview_decision.as_deref(), Some("after"));
    assert_eq!(action.loop_section.as_deref(), Some("climax"));
    assert_eq!(action.loop_start_beat, Some(8.0));
    assert_eq!(action.field_auto_weave, Some(true));
    assert_eq!(action.show_automation.as_deref(), Some("gain_db"));
    assert_eq!(action.open_sound_maker.as_deref(), Some("sketch"));
    assert_eq!(action.open_songkits, Some(true));
    assert_eq!(
        action.blend_songkits.as_deref(),
        Some(
            [
                "hendrix_little_wing".to_owned(),
                "miles_davis".to_owned(),
                "shpongle_star_banner".to_owned(),
            ]
            .as_slice()
        )
    );
    assert_eq!(action.add_perc_ensemble.as_deref(), Some("indian_sacred"));

    let requests = server.join().unwrap();
    let second = body(&requests[1]);
    let results = second["messages"][2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 7);
    for r in results {
        assert_eq!(r["is_error"], true, "{r}");
    }
}

#[test]
fn rebase_merges_added_tracks_clips_fx_and_links_without_breaking_order() {
    let base = r#"
tempo_bpm = 110
key = "D minor"
order = ["lead"]

[tracks.lead.instrument]
kind = "synth"

[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D4 1 0.8"
"#;

    // Preview 1 (`theirs`) added track `bass`, appended a second clip on `lead`, and added reverb `verb`.
    let theirs = r#"
tempo_bpm = 110
key = "D minor"
order = ["lead", "bass"]

[[links]]
from = "bass"
to = "lead"
sound_warp = 0.45

[tracks.lead.instrument]
kind = "synth"

[[tracks.lead.fx]]
name = "verb"
kind = "reverb"
params = { mix = 0.25 }

[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D4 1 0.8"

[[tracks.lead.clips]]
kind = "notes"
start_beats = 4
length_beats = 4
notes = "0 F4 1 0.85"

[tracks.bass.instrument]
kind = "synth"

[[tracks.bass.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D2 2 0.9"
"#;

    // Follow-up draft (`ours`, built from `base`) added track `drums`, appended a third clip on `lead`,
    // and added compressor `comp`.
    let ours = r#"
tempo_bpm = 110
key = "D minor"
order = ["lead", "drums"]

[tracks.lead.instrument]
kind = "synth"

[[tracks.lead.fx]]
name = "comp"
kind = "compressor"

[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D4 1 0.8"

[[tracks.lead.clips]]
kind = "notes"
start_beats = 8
length_beats = 4
notes = "0 A4 1 0.9"

[tracks.drums.instrument]
kind = "kala"

[[tracks.drums.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 36 0.5 0.95"
"#;

    // Both strict `merge` and `merge_sequential` should preserve all three tracks, all three clips,
    // both named effects, and valid `order`!
    for strict in [true, false] {
        let merged = if strict {
            crate::diff::merge(base, ours, theirs).expect("disjoint track/clip/fx merge")
        } else {
            crate::diff::merge_sequential(base, ours, theirs).expect("sequential merge")
        };
        let parsed = nada_core::Project::parse(&merged).expect("merged project must validate");
        assert_eq!(
            parsed.order,
            vec!["lead".to_owned(), "bass".to_owned(), "drums".to_owned()]
        );
        assert_eq!(parsed.tracks["lead"].clips.len(), 3);
        assert_eq!(parsed.tracks["lead"].fx.len(), 2);
        assert_eq!(parsed.links.len(), 1);
    }

    // Also verify `PendingChange::rebase_onto_text` directly.
    let dir = ProjectDir::new();
    nada_core::commit(&dir.0, theirs).unwrap();
    let mut change = PendingChange {
        dir: dir.0.clone(),
        original_text: base.into(),
        proposed_text: ours.into(),
        diff: ProjectDiff::between(base, ours),
        generated_files: Vec::new(),
        wrote_full_project: true,
    };
    change.rebase_onto_text(theirs, true).unwrap();
    let rebased = nada_core::Project::parse(&change.proposed_text).unwrap();
    assert_eq!(
        rebased.order,
        vec!["lead".to_owned(), "bass".to_owned(), "drums".to_owned()]
    );
    assert_eq!(rebased.tracks["lead"].clips.len(), 3);
}

#[test]
fn rebasing_to_another_project_preserves_old_undo_and_redo_audio() {
    let old = ProjectDir::new();
    let new = ProjectDir::new();
    let blank = old.text();
    let take = |name| format!("{blank}\n[sounds.take]\nfile = \"sounds/{name}.wav\"\n");
    for name in ["undo", "redo", "unused"] {
        write_recording_fixture(&old, &format!("sounds/{name}.wav"));
    }
    nada_core::commit(&old.0, &take("undo")).unwrap();
    nada_core::commit(&old.0, &blank).unwrap();
    nada_core::commit(&old.0, &take("redo")).unwrap();
    nada_core::undo(&old.0).unwrap();

    let mut draft = Draft::open(&old.0).unwrap();
    draft.replace(take("redo")).unwrap();
    let mut change = draft.pending();
    change.generated_files = ["undo", "redo", "unused"]
        .map(|name| old.0.join(format!("sounds/{name}.wav")))
        .to_vec();
    change.rebase_onto_loaded_doc(&new.0, &new.text()).unwrap();

    assert_eq!(change.generated_files, [new.0.join("sounds/redo.wav")]);
    assert!(new.0.join("sounds/redo.wav").is_file());
    assert!(!old.0.join("sounds/unused.wav").exists());
    nada_core::undo(&old.0).unwrap();
    let restored = nada_core::Session::open(&old.0).unwrap();
    assert_eq!(restored.project.sounds["take"].file, "sounds/undo.wav");
    nada_core::redo(&old.0).unwrap();
    nada_core::redo(&old.0).unwrap();
    let restored = nada_core::Session::open(&old.0).unwrap();
    assert_eq!(restored.project.sounds["take"].file, "sounds/redo.wav");
}

#[test]
fn rebase_onto_loaded_doc_handles_undo_and_new_project_cleanly() {
    // 1. Same-directory `undo`: undone step had added `ghost`; draft adds `pad`.
    let before_undo = r#"
tempo_bpm = 96
key = "D minor"
order = ["keys", "ghost"]

[tracks.keys.instrument]
kind = "synth"

[tracks.ghost.instrument]
kind = "synth"
"#;
    let after_undo = r#"
tempo_bpm = 96
key = "D minor"
order = ["keys"]

[tracks.keys.instrument]
kind = "synth"
"#;
    let draft_text = r#"
tempo_bpm = 96
key = "D minor"
order = ["keys", "ghost", "pad"]

[tracks.keys.instrument]
kind = "synth"

[tracks.ghost.instrument]
kind = "synth"

[tracks.pad.instrument]
kind = "synth"
"#;
    let same_dir = ProjectDir::new();
    nada_core::commit(&same_dir.0, after_undo).unwrap();
    let mut undo_draft = PendingChange {
        dir: same_dir.0.clone(),
        original_text: before_undo.into(),
        proposed_text: draft_text.into(),
        diff: ProjectDiff::between(before_undo, draft_text),
        generated_files: Vec::new(),
        wrote_full_project: false,
    };
    undo_draft
        .rebase_onto_loaded_doc(&same_dir.0, after_undo)
        .unwrap();
    let parsed_undo = nada_core::Project::parse(&undo_draft.proposed_text).unwrap();
    assert_eq!(parsed_undo.order, vec!["keys".to_owned(), "pad".to_owned()]);
    assert!(!parsed_undo.tracks.contains_key("ghost"));
    assert!(parsed_undo.tracks.contains_key("pad"));

    // 2. Cross-directory `new_project` with full `write_project` (`wrote_full_project = true`):
    // draft keeps `tempo_bpm = 96` and `key = "D minor"` even though they matched `before_undo`.
    let old_dir = ProjectDir::new();
    nada_core::commit(&old_dir.0, before_undo).unwrap();
    let new_void_dir = ProjectDir::new();
    let blank_void_text = nada_core::Project::default().to_text().unwrap();
    nada_core::commit(&new_void_dir.0, &blank_void_text).unwrap();

    let fresh_draft_for_void = r#"
tempo_bpm = 96
key = "D minor"
order = ["sitar"]

[tracks.sitar.instrument]
kind = "guitar"
"#;
    let mut new_proj_draft = PendingChange {
        dir: old_dir.0.clone(),
        original_text: before_undo.into(),
        proposed_text: fresh_draft_for_void.into(),
        diff: ProjectDiff::between(before_undo, fresh_draft_for_void),
        generated_files: Vec::new(),
        wrote_full_project: true,
    };
    new_proj_draft
        .rebase_onto_loaded_doc(&new_void_dir.0, &blank_void_text)
        .unwrap();
    let parsed_void = nada_core::Project::parse(&new_proj_draft.proposed_text).unwrap();
    assert_eq!(parsed_void.tempo_bpm, 96.0);
    assert_eq!(parsed_void.key, "D minor");
    assert_eq!(parsed_void.order, vec!["sitar".to_owned()]);
    assert_eq!(new_proj_draft.dir, new_void_dir.0);
    assert_eq!(new_proj_draft.original_text, blank_void_text);

    // 3. Cross-directory `new_project` with incremental `edit_project` (`wrote_full_project = false`)
    // that only changed `tempo_bpm = 96 -> 108` MUST NOT carry old tracks `keys` and `ghost` over,
    // AND must NEVER unlink a generated WAV that `old_dir/project.toml` concurrently registered!
    let shared_wav = old_dir.0.join("sounds/shared.wav");
    fs::create_dir_all(shared_wav.parent().unwrap()).unwrap();
    nada_gen::Audio::from_stereo(vec![[0.1; 2]; 512])
        .unwrap()
        .save_wav(&shared_wav)
        .unwrap();
    nada_core::commit(
        &old_dir.0,
        r#"
tempo_bpm = 96
order = ["keys"]
[sounds.shared]
file = "sounds/shared.wav"
[tracks.keys.instrument]
kind = "synth"
"#,
    )
    .unwrap();
    let incremental_proposed = before_undo.replace("tempo_bpm = 96", "tempo_bpm = 108");
    let new_void_dir_2 = ProjectDir::new();
    nada_core::commit(&new_void_dir_2.0, &blank_void_text).unwrap();
    let mut inc_draft = PendingChange {
        dir: old_dir.0.clone(),
        original_text: before_undo.into(),
        proposed_text: incremental_proposed.clone(),
        diff: ProjectDiff::between(before_undo, &incremental_proposed),
        generated_files: vec![shared_wav.clone()],
        wrote_full_project: false,
    };
    inc_draft
        .rebase_onto_loaded_doc(&new_void_dir_2.0, &blank_void_text)
        .unwrap();
    let parsed_inc = nada_core::Project::parse(&inc_draft.proposed_text).unwrap();
    assert_eq!(parsed_inc.tempo_bpm, 108.0);
    assert!(
        parsed_inc.tracks.is_empty() && parsed_inc.order.is_empty(),
        "incremental tempo edit with new_project must not leak old tracks: {:?}",
        parsed_inc.order
    );
    assert!(
        shared_wav.is_file(),
        "WAV referenced by old_dir/project.toml must never be unlinked on cross-dir rebase"
    );

    // 4. Destination symlink escape on cross-dir rebase MUST be refused without creating external
    // subdirectories, colliding destination WAV names allocate a fresh `take-2.wav` instead of
    // substituting unrelated audio, incremental `new_project` appending a clip onto an existing
    // track drops old clips, and `Undo` removing an imported WAV registration preserves `[sounds]`
    // when the WAV still exists on disk and the draft uses it!
    #[cfg(unix)]
    {
        let outside_dir = ProjectDir::new();
        let symlink_void_dir = ProjectDir::new();
        nada_core::commit(&symlink_void_dir.0, &blank_void_text).unwrap();
        std::os::unix::fs::symlink(&outside_dir.0, symlink_void_dir.0.join("media")).unwrap();
        let media_src = old_dir.0.join("media/new/take.wav");
        fs::create_dir_all(media_src.parent().unwrap()).unwrap();
        nada_gen::Audio::from_stereo(vec![[0.1; 2]; 256])
            .unwrap()
            .save_wav(&media_src)
            .unwrap();
        let symlink_draft_txt = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.take]
file = "media/new/take.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "take"
start_beats = 0
length_beats = 1
"#;
        let mut sym_draft = PendingChange {
            dir: old_dir.0.clone(),
            original_text: blank_void_text.clone(),
            proposed_text: symlink_draft_txt.into(),
            diff: ProjectDiff::between(&blank_void_text, symlink_draft_txt),
            generated_files: Vec::new(),
            wrote_full_project: true,
        };
        assert!(
            sym_draft
                .rebase_onto_loaded_doc(&symlink_void_dir.0, &blank_void_text)
                .is_err(),
            "symlinked destination subdir must be rejected"
        );
        assert!(
            !outside_dir.0.join("new").exists(),
            "rebase must not create subdirectories inside external symlink target"
        );
    }

    // Colliding `sounds/take.wav` with different bytes in `new_dir` allocates `sounds/take-2.wav`
    // and rewrites `sound.file` in `proposed_text` so the draft keeps its own audio!
    let collide_src_dir = ProjectDir::new();
    nada_core::commit(&collide_src_dir.0, &blank_void_text).unwrap();
    let src_take = collide_src_dir.0.join("sounds/take.wav");
    fs::create_dir_all(src_take.parent().unwrap()).unwrap();
    nada_gen::Audio::from_stereo(vec![[0.25; 2]; 256])
        .unwrap()
        .save_wav(&src_take)
        .unwrap();
    let src_bytes = fs::read(&src_take).unwrap();

    let collide_dst_dir = ProjectDir::new();
    nada_core::commit(&collide_dst_dir.0, &blank_void_text).unwrap();
    let dst_existing = collide_dst_dir.0.join("sounds/take.wav");
    fs::create_dir_all(dst_existing.parent().unwrap()).unwrap();
    nada_gen::Audio::from_stereo(vec![[-0.4; 2]; 512])
        .unwrap()
        .save_wav(&dst_existing)
        .unwrap();
    let dst_orig_bytes = fs::read(&dst_existing).unwrap();

    let collide_draft_txt = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.take]
file = "sounds/take.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "take"
start_beats = 0
length_beats = 1
"#;
    let mut collide_draft = PendingChange {
        dir: collide_src_dir.0.clone(),
        original_text: blank_void_text.clone(),
        proposed_text: collide_draft_txt.into(),
        diff: ProjectDiff::between(&blank_void_text, collide_draft_txt),
        generated_files: vec![src_take.clone()],
        wrote_full_project: true,
    };
    collide_draft
        .rebase_onto_loaded_doc(&collide_dst_dir.0, &blank_void_text)
        .unwrap();
    let rebased_collide = nada_core::Project::parse(&collide_draft.proposed_text).unwrap();
    assert_eq!(rebased_collide.sounds["take"].file, "sounds/take-2.wav");
    assert_eq!(
        fs::read(&dst_existing).unwrap(),
        dst_orig_bytes,
        "existing destination sounds/take.wav must remain untouched"
    );
    assert_eq!(
        fs::read(collide_dst_dir.0.join("sounds/take-2.wav")).unwrap(),
        src_bytes,
        "rebased draft audio must be preserved at sounds/take-2.wav"
    );

    // Incremental `new_project` appending a second clip to `lead` strips `lead`'s old AUDIO clip
    // (and drops its unreferenced `[sounds.old_loop]`), even when `lead` uses a sampler sound `pad_snd`!
    let old_with_clip = r#"
tempo_bpm = 120
order = ["lead"]
[sounds.old_loop]
file = "sounds/old_loop.wav"
[sounds.pad_snd]
file = "sounds/pad_snd.wav"
[tracks.lead.instrument]
kind = "sampler"
sound = "pad_snd"
[[tracks.lead.clips]]
kind = "audio"
sound = "old_loop"
start_beats = 0
length_beats = 4
"#;
    let inc_appended_clip = r#"
tempo_bpm = 120
order = ["lead"]
[sounds.old_loop]
file = "sounds/old_loop.wav"
[sounds.pad_snd]
file = "sounds/pad_snd.wav"
[tracks.lead.instrument]
kind = "sampler"
sound = "pad_snd"
[[tracks.lead.clips]]
kind = "audio"
sound = "old_loop"
start_beats = 0
length_beats = 4
[[tracks.lead.clips]]
kind = "notes"
start_beats = 8
length_beats = 4
notes = "0 G4 1 0.9"
"#;
    let inc_clip_draft = PendingChange {
        dir: old_dir.0.clone(),
        original_text: old_with_clip.into(),
        proposed_text: inc_appended_clip.into(),
        diff: ProjectDiff::between(old_with_clip, inc_appended_clip),
        generated_files: Vec::new(),
        wrote_full_project: false,
    };
    let projected_blank = inc_clip_draft.project_onto_blank(&blank_void_text).unwrap();
    let parsed_blank = nada_core::Project::parse(&projected_blank).unwrap();
    assert_eq!(parsed_blank.tracks["lead"].clips.len(), 1);
    assert!(
        !parsed_blank.sounds.contains_key("old_loop"),
        "stripped old audio clip's unreferenced sound must not leak"
    );
    assert!(
        parsed_blank.sounds.contains_key("pad_snd"),
        "sampler instrument's sound must be carried across"
    );
    match &parsed_blank.tracks["lead"].clips[0] {
        nada_core::project::Clip::Notes(nc) => assert_eq!(nc.start_beats, 8.0),
        _ => panic!("expected notes clip"),
    }

    // Same-dir `Undo` removing `[sounds.take]` while `media/take.wav` remains on disk + draft adds clip:
    let imported_wav = old_dir.0.join("media/take.wav");
    fs::create_dir_all(imported_wav.parent().unwrap()).unwrap();
    nada_gen::Audio::from_stereo(vec![[0.1; 2]; 256])
        .unwrap()
        .save_wav(&imported_wav)
        .unwrap();
    let rev1_imported = "[sounds.take]\nfile = \"media/take.wav\"\n";
    let imported_draft_txt = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.take]
file = "media/take.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "take"
start_beats = 0
length_beats = 1
"#;
    let mut undo_wav_draft = PendingChange {
        dir: old_dir.0.clone(),
        original_text: rev1_imported.into(),
        proposed_text: imported_draft_txt.into(),
        diff: ProjectDiff::between(rev1_imported, imported_draft_txt),
        generated_files: Vec::new(),
        wrote_full_project: false,
    };
    undo_wav_draft
        .rebase_onto_loaded_doc(&old_dir.0, &blank_void_text)
        .unwrap();
    let parsed_after_wav_undo = nada_core::Project::parse(&undo_wav_draft.proposed_text).unwrap();
    assert!(parsed_after_wav_undo.sounds.contains_key("take"));
}

#[test]
fn merge_preserves_order_placement_fx_reorder_clip_fields_1bpm_tide_and_prunes_orphan_send_auto() {
    // 1. Inserting `b` between `a` and `c` while the other side appends `d` -> `[a, b, c, d]`,
    // plus moving `comp` before `eq` while the other side tweaks `eq` parameter `high_db`,
    // plus independent audio clip edits (`gain_db` vs `fade_in_ms`), plus 1 BPM distinct-frame Tide!
    let base = r#"
tempo_bpm = 1
order = ["a", "c"]
tide = [{ beat = 0.0, value = 0.2 }]

[sounds.loop]
file = "sounds/loop.wav"

[tracks.a.instrument]
kind = "synth"
[[tracks.a.fx]]
name = "eq"
kind = "eq"
[tracks.a.fx.params]
high_db = 0.0
[[tracks.a.fx]]
name = "comp"
kind = "compressor"
[tracks.a.fx.params]
ratio = 4.0
[[tracks.a.clips]]
kind = "audio"
sound = "loop"
start_beats = 0
length_beats = 1
gain_db = 0.0
fade_in_ms = 0.0

[tracks.c.instrument]
kind = "synth"
"#;

    let theirs = r#"
tempo_bpm = 1
order = ["a", "c", "d"]
tide = [{ beat = 0.0, value = 0.2 }, { beat = 1.0000004, value = 0.8 }]

[sounds.loop]
file = "sounds/loop.wav"

[tracks.a.instrument]
kind = "synth"
[[tracks.a.fx]]
name = "eq"
kind = "eq"
[tracks.a.fx.params]
high_db = 3.0
[[tracks.a.fx]]
name = "comp"
kind = "compressor"
[tracks.a.fx.params]
ratio = 4.0
[[tracks.a.clips]]
kind = "audio"
sound = "loop"
start_beats = 0
length_beats = 1
gain_db = 0.0
fade_in_ms = 45.0

[tracks.c.instrument]
kind = "synth"

[tracks.d.instrument]
kind = "synth"
"#;

    let ours = r#"
tempo_bpm = 1
order = ["a", "b", "c"]
tide = [{ beat = 0.0, value = 0.2 }, { beat = 1.0, value = 0.5 }]

[sounds.loop]
file = "sounds/loop.wav"

[tracks.a.instrument]
kind = "synth"
[[tracks.a.fx]]
name = "comp"
kind = "compressor"
[tracks.a.fx.params]
ratio = 4.0
[[tracks.a.fx]]
name = "eq"
kind = "eq"
[tracks.a.fx.params]
high_db = 0.0
[[tracks.a.clips]]
kind = "audio"
sound = "loop"
start_beats = 0
length_beats = 1
gain_db = -3.5
fade_in_ms = 0.0

[tracks.b.instrument]
kind = "synth"

[tracks.c.instrument]
kind = "synth"
"#;

    for strict in [true, false] {
        let merged = if strict {
            crate::diff::merge(base, ours, theirs).expect("strict merge must converge")
        } else {
            crate::diff::merge_sequential(base, ours, theirs).expect("sequential merge")
        };
        let p = nada_core::Project::parse(&merged).expect("merged project must validate");
        assert_eq!(p.order, vec!["a", "b", "c", "d"]);
        assert_eq!(
            p.tracks["a"]
                .fx
                .iter()
                .map(|d| d.name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec!["comp", "eq"]
        );
        assert_eq!(
            p.tracks["a"].fx[0].params["ratio"],
            nada_core::project::Setting::Number(4.0)
        );
        assert_eq!(
            p.tracks["a"].fx[1].params["high_db"],
            nada_core::project::Setting::Number(3.0)
        );
        match &p.tracks["a"].clips[0] {
            nada_core::project::Clip::Audio(c) => {
                assert_eq!(c.gain_db, -3.5);
                assert_eq!(c.fade_in_ms, 45.0);
            }
            _ => panic!("expected audio clip"),
        }
        assert_eq!(p.tide.len(), 3);
        assert!(p.tide[1].beat < p.tide[2].beat);
    }

    // 2. Undo removes a return `[returns.hall]` while draft adds a track sending + automating `sends.hall.gain_db`.
    let base_ret = r#"
tempo_bpm = 120
order = ["lead"]
[returns.hall]
[[returns.hall.fx]]
name = "verb"
kind = "reverb"
[tracks.lead.instrument]
kind = "synth"
"#;
    let theirs_after_undo = r#"
tempo_bpm = 120
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
"#;
    let ours_with_send_auto = r#"
tempo_bpm = 120
order = ["lead", "arp"]
[returns.hall]
[[returns.hall.fx]]
name = "verb"
kind = "reverb"
[tracks.lead.instrument]
kind = "synth"
[tracks.arp.instrument]
kind = "synth"
[tracks.arp.sends]
hall = -6.0
[tracks.arp.automation]
"sends.hall.gain_db" = [[0, -6.0], [4, -2.0]]
"#;
    let merged_ret =
        crate::diff::merge_sequential(base_ret, ours_with_send_auto, theirs_after_undo).unwrap();
    let parsed_ret =
        nada_core::Project::parse(&merged_ret).expect("orphan send automation must be pruned");
    assert!(parsed_ret.tracks["arp"].sends.is_empty());
    assert!(parsed_ret.tracks["arp"].automation.is_empty());

    // 3. Moved clip + multi-clip gain edit (both directions, strict & sequential):
    // Base has clips A@0 and B@4; one side moves A to beat 8, the other changes gain_db on both A and B.
    let base_mv = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.a]
file = "sounds/a.wav"
[sounds.b]
file = "sounds/b.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "a"
start_beats = 0
length_beats = 4
gain_db = 0.0
[[tracks.vox.clips]]
kind = "audio"
sound = "b"
start_beats = 4
length_beats = 4
gain_db = 0.0
"#;
    let moved_a = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.a]
file = "sounds/a.wav"
[sounds.b]
file = "sounds/b.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "a"
start_beats = 8
length_beats = 4
gain_db = 0.0
[[tracks.vox.clips]]
kind = "audio"
sound = "b"
start_beats = 4
length_beats = 4
gain_db = 0.0
"#;
    let gained_both = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.a]
file = "sounds/a.wav"
[sounds.b]
file = "sounds/b.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "a"
start_beats = 0
length_beats = 4
gain_db = -4.0
[[tracks.vox.clips]]
kind = "audio"
sound = "b"
start_beats = 4
length_beats = 4
gain_db = -2.0
"#;
    for (ours_side, theirs_side) in [(gained_both, moved_a), (moved_a, gained_both)] {
        for strict in [true, false] {
            let m = if strict {
                crate::diff::merge(base_mv, ours_side, theirs_side).unwrap()
            } else {
                crate::diff::merge_sequential(base_mv, ours_side, theirs_side).unwrap()
            };
            let pm = nada_core::Project::parse(&m).unwrap();
            assert_eq!(
                pm.tracks["vox"].clips.len(),
                2,
                "moved clip must never duplicate: {m}"
            );
            let mut clips_by_sound = std::collections::BTreeMap::new();
            for clip in &pm.tracks["vox"].clips {
                if let nada_core::project::Clip::Audio(ac) = clip {
                    clips_by_sound.insert(ac.sound.as_str(), (ac.start_beats, ac.gain_db));
                }
            }
            assert_eq!(clips_by_sound["a"], (8.0, -4.0));
            assert_eq!(clips_by_sound["b"], (4.0, -2.0));
        }
    }

    // 4. Swapping two clips (`a` at 0 <-> `b` at 4) while changing `a`'s gain must apply the
    // gain change to `a` (now at beat 4), never to `b`!
    let swapped = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.a]
file = "sounds/a.wav"
[sounds.b]
file = "sounds/b.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "b"
start_beats = 0
length_beats = 4
gain_db = 0.0
[[tracks.vox.clips]]
kind = "audio"
sound = "a"
start_beats = 4
length_beats = 4
gain_db = 0.0
"#;
    let gain_only_a = r#"
tempo_bpm = 120
order = ["vox"]
[sounds.a]
file = "sounds/a.wav"
[sounds.b]
file = "sounds/b.wav"
[tracks.vox]
[[tracks.vox.clips]]
kind = "audio"
sound = "a"
start_beats = 0
length_beats = 4
gain_db = -5.5
[[tracks.vox.clips]]
kind = "audio"
sound = "b"
start_beats = 4
length_beats = 4
gain_db = 0.0
"#;
    for strict in [true, false] {
        let m = if strict {
            crate::diff::merge(base_mv, gain_only_a, swapped).unwrap()
        } else {
            crate::diff::merge_sequential(base_mv, gain_only_a, swapped).unwrap()
        };
        let pm = nada_core::Project::parse(&m).unwrap();
        let mut by_sound = std::collections::BTreeMap::new();
        for clip in &pm.tracks["vox"].clips {
            if let nada_core::project::Clip::Audio(ac) = clip {
                by_sound.insert(ac.sound.as_str(), (ac.start_beats, ac.gain_db));
            }
        }
        assert_eq!(by_sound["a"], (4.0, -5.5));
        assert_eq!(by_sound["b"], (0.0, 0.0));
    }

    // 5. Inline track tables (`tracks = { lead = { clips = [...] } }`) merge clip fields and prune
    // orphan sends/automation; and sequential Tide merge after a 120 -> 240 BPM jump keeps BOTH points!
    let inline_base = r#"
tempo_bpm = 120
order = ["lead"]
tide = [{ beat = 1.0, value = 0.2 }]
returns = { hall = { fx = [{ name = "verb", kind = "reverb" }] } }
sounds = { loop = { file = "sounds/loop.wav" } }
tracks = { lead = { sends = { hall = -6.0 }, automation = { "sends.hall.gain_db" = [[0, -6.0], [4, -2.0]] }, clips = [{ kind = "audio", sound = "loop", start_beats = 0.0, length_beats = 4.0, gain_db = 0.0, fade_in_ms = 0.0 }] } }
"#;
    let inline_theirs = r#"
tempo_bpm = 240
order = ["lead"]
tide = [{ beat = 1.0, value = 0.2 }]
sounds = { loop = { file = "sounds/loop.wav" } }
tracks = { lead = { clips = [{ kind = "audio", sound = "loop", start_beats = 0.0, length_beats = 4.0, gain_db = 0.0, fade_in_ms = 30.0 }] } }
"#;
    let inline_ours = r#"
tempo_bpm = 120
order = ["lead"]
tide = [{ beat = 1.0, value = 0.2 }, { beat = 1.00003, value = 0.85 }]
returns = { hall = { fx = [{ name = "verb", kind = "reverb" }] } }
sounds = { loop = { file = "sounds/loop.wav" } }
tracks = { lead = { sends = { hall = -6.0 }, automation = { "sends.hall.gain_db" = [[0, -6.0], [4, -2.0]] }, clips = [{ kind = "audio", sound = "loop", start_beats = 0.0, length_beats = 4.0, gain_db = -3.0, fade_in_ms = 0.0 }] } }
"#;
    assert!(
        crate::diff::merge(inline_base, inline_ours, inline_theirs).is_none(),
        "strict merge must reject frame-colliding Tide points after tempo change"
    );
    let inline_seq =
        crate::diff::merge_sequential(inline_base, inline_ours, inline_theirs).unwrap();
    let p_inline = nada_core::Project::parse(&inline_seq).unwrap();
    assert_eq!(p_inline.tide.len(), 2, "both Tide points must survive");
    assert!((p_inline.tide[0].value - 0.2).abs() < 1e-6);
    assert!((p_inline.tide[1].value - 0.85).abs() < 1e-6);
    assert!(p_inline.tracks["lead"].sends.is_empty());
    assert!(p_inline.tracks["lead"].automation.is_empty());
    match &p_inline.tracks["lead"].clips[0] {
        nada_core::project::Clip::Audio(ac) => {
            assert_eq!(ac.gain_db, -3.0);
            assert_eq!(ac.fade_in_ms, 30.0);
        }
        _ => panic!("expected audio clip"),
    }

    // 6. Swapping 1-beat and 2-beat clips sharing the same `sound` + `offset_s` while adding a fade
    // to the 1-beat clip keeps the fade on the 1-beat clip in BOTH strict and sequential merges;
    // sub-nanobeat Tide points on frames 0 and 1 (`0.0000208332` and `0.0000208334` at 120 BPM)
    // merge cleanly in BOTH modes; and sequential Undo removing a track prunes orphaned `sidechain`
    // on BOTH `master` and `returns` effects!
    let same_snd_base = r#"
tempo_bpm = 120
order = ["drums"]
tide = []
[sounds.hit]
file = "sounds/hit.wav"
[tracks.drums]
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 0
length_beats = 1
fade_in_ms = 0.0
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 4
length_beats = 2
fade_in_ms = 0.0
"#;
    let same_snd_swapped = r#"
tempo_bpm = 120
order = ["drums"]
tide = [{ beat = 0.0000208332, value = 0.25 }]
[sounds.hit]
file = "sounds/hit.wav"
[tracks.drums]
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 0
length_beats = 2
fade_in_ms = 0.0
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 4
length_beats = 1
fade_in_ms = 0.0
"#;
    let same_snd_faded = r#"
tempo_bpm = 120
order = ["drums"]
tide = [{ beat = 0.0000208334, value = 0.75 }]
[sounds.hit]
file = "sounds/hit.wav"
[tracks.drums]
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 0
length_beats = 1
fade_in_ms = 25.0
[[tracks.drums.clips]]
kind = "audio"
sound = "hit"
start_beats = 4
length_beats = 2
fade_in_ms = 0.0
"#;
    for strict in [true, false] {
        let merged = if strict {
            crate::diff::merge(same_snd_base, same_snd_faded, same_snd_swapped)
                .expect("distinct-frame Tide points must merge cleanly in strict mode")
        } else {
            crate::diff::merge_sequential(same_snd_base, same_snd_faded, same_snd_swapped).unwrap()
        };
        let pm = nada_core::Project::parse(&merged).unwrap();
        assert_eq!(pm.tide.len(), 2);
        assert!((pm.tide[0].value - 0.25).abs() < 1e-6);
        assert!((pm.tide[1].value - 0.75).abs() < 1e-6);
        let mut by_len = std::collections::BTreeMap::new();
        for clip in &pm.tracks["drums"].clips {
            if let nada_core::project::Clip::Audio(ac) = clip {
                by_len.insert(ac.length_beats as u32, (ac.start_beats, ac.fade_in_ms));
            }
        }
        assert_eq!(
            by_len[&1],
            (4.0, 25.0),
            "fade must stay on the 1-beat clip after swap"
        );
        assert_eq!(by_len[&2], (0.0, 0.0));
    }

    let sc_base = r#"
tempo_bpm = 120
order = ["drums", "kick"]
return_order = ["hall"]
[tracks.drums.instrument]
kind = "synth"
[tracks.kick.instrument]
kind = "synth"
[returns.hall]
[[returns.hall.fx]]
name = "duck"
kind = "compressor"
"#;
    let sc_after_undo = r#"
tempo_bpm = 120
order = ["drums"]
return_order = ["hall"]
[tracks.drums.instrument]
kind = "synth"
[returns.hall]
[[returns.hall.fx]]
name = "duck"
kind = "compressor"
"#;
    let sc_draft = r#"
tempo_bpm = 120
order = ["drums", "kick"]
return_order = ["hall"]
[tracks.drums.instrument]
kind = "synth"
[tracks.kick.instrument]
kind = "synth"
[returns.hall]
[[returns.hall.fx]]
name = "duck"
kind = "compressor"
sidechain = "kick"
[[master.fx]]
name = "glue"
kind = "compressor"
sidechain = "kick"
"#;
    let sc_merged = crate::diff::merge_sequential(sc_base, sc_draft, sc_after_undo).unwrap();
    let sc_proj = nada_core::Project::parse(&sc_merged)
        .expect("orphaned master & return sidechains must be pruned after Undo");
    assert_eq!(sc_proj.master.fx[0].sidechain, None);
    assert_eq!(sc_proj.returns["hall"].fx[0].sidechain, None);
}

#[test]
fn klankreis_adds_the_composition_lens_only_when_enabled() {
    let dir = ProjectDir::new();
    let mut direction = Direction {
        studio: StudioContext {
            tuning: Some("22_shruti".into()),
            raga: Some("desh".into()),
            ascent: Some(0.5),
            tanpura_active: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let brief = direction.brief().unwrap();
    assert!(brief.contains(
        "Klankreis: false, tuning: 22_shruti, raga: desh, ascent: 0.5, tanpura_active: true"
    ));
    assert!(!brief.contains("Klankreis (Nada Yoga)"));

    direction.studio.klankreis = true;
    let content = direction.turn_content(&dir.text(), None, PROMPT, false);
    let brief = content[1]["text"].as_str().unwrap();
    for phrase in [
        "Klankreis (Nada Yoga)",
        "22_shruti",
        "living tanpura",
        "Arohana/Avarohana",
        "0.1 Hz",
        "Uit stilte -> Eerste pols -> Volle stroom -> Terug naar rust",
        "warm, plain Dutch",
        "zero Sanskrit jargon",
        "PROEF",
    ] {
        assert!(brief.contains(phrase), "{phrase}");
    }
    assert!(!brief.contains('\u{2014}'));
    assert_eq!(content.last().unwrap()["text"], PROMPT);
}

#[test]
fn klankreis_tool_validates_every_setting_and_applies_one_project_edit() {
    let valid = json!({
        "set_tuning": "just_5",
        "set_raga": "desh",
        "set_ascent": 0.5,
        "set_tanpura": true,
        "apply_sadhana_arc": true,
    });
    let tools = tools::definitions();
    let control = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "control_studio")
        .unwrap();
    for field in valid.as_object().unwrap().keys() {
        assert!(control["input_schema"]["properties"].get(field).is_some());
    }
    let action = StudioAction::parse_json(&valid.to_string()).unwrap();
    let mut project = Project::default();
    action.apply_klankreis(&mut project);
    project.validate().unwrap();
    assert_eq!(project.tuning.as_deref(), Some("just_5"));
    assert_eq!(project.raga.as_deref(), Some("desh"));
    assert_eq!(project.ascent, Some(0.5));
    assert!(project.tanpura.unwrap().enabled);
    assert_eq!(project.sections.len(), 4);

    for (field, invalid) in [
        ("set_tuning", json!("equal")),
        ("set_raga", json!("warm_hart")),
        ("set_ascent", json!(1.01)),
        ("set_ascent", json!(-0.1)),
        ("set_tanpura", json!("on")),
        ("apply_sadhana_arc", Value::Null),
        ("unknown", json!(true)),
    ] {
        let input = json!({ (field): invalid });
        let error = StudioAction::parse_json(&input.to_string()).unwrap_err();
        assert!(error.contains(field), "{error}");
    }
}
