use super::*;
use crate::test_http::{JOB_ID, Reply, part, serve, started};

const KEY: &str = "fake-secret-should-never-leak";
const MP3: &[u8] = include_bytes!("../../tests/fixtures/tone.mp3");

fn text_settings() -> StableAudio<'static> {
    StableAudio {
        prompt: "A string and a woodblock",
        seconds: 12.5,
        seed: 0,
        steps: 7,
        cfg_scale: 4.25,
        source: None,
    }
}

#[test]
fn stability_posts_text_then_polls_for_binary_audio_and_seed() {
    let (url, server) = serve(vec![
        started(),
        Reply::new(
            202,
            format!(r#"{{"id":"{JOB_ID}","status":"in-progress"}}"#),
        ),
        Reply::new(200, b"test audio")
            .header("finish-reason", "SUCCESS")
            .header("Seed", "9123"),
    ]);
    let result = stability(
        &format!("{url}/v2beta"),
        KEY,
        text_settings(),
        Duration::ZERO,
    )
    .unwrap();
    assert_eq!(result.bytes, b"test audio");
    assert_eq!(result.seed, Some(9123));
    let requests = server.join().unwrap();
    let post = &requests[0];
    assert_eq!(
        post.line,
        "POST /v2beta/audio/stable-audio/text-to-audio HTTP/1.1"
    );
    assert!(post.headers["content-type"].starts_with("multipart/form-data; boundary="));
    assert_eq!(post.headers["authorization"], format!("Bearer {KEY}"));
    for (field, value) in [
        ("prompt", "A string and a woodblock"),
        ("duration", "12.5"),
        ("seed", "0"),
        ("steps", "7"),
        ("cfg_scale", "4.25"),
        ("output_format", "wav"),
        ("model", STABILITY_MODEL),
    ] {
        assert_eq!(part(post, field), Some(value.as_bytes()), "{field}");
    }
    assert!(part(post, "audio").is_none());
    assert!(part(post, "strength").is_none());
    for poll in &requests[1..] {
        assert_eq!(
            poll.line,
            format!("GET /v2beta/audio/results/{JOB_ID} HTTP/1.1")
        );
        assert_eq!(poll.headers["accept"], "audio/*");
        assert_eq!(poll.headers["authorization"], format!("Bearer {KEY}"));
    }
}

#[test]
fn elevenlabs_requests_v3_mp3_by_default_and_wav_on_request() {
    let (url, server) = serve(vec![Reply::new(200, MP3), Reply::new(200, b"wav")]);
    let result = elevenlabs(&url, KEY, "rustling leaves", Some(3.5), true, 0.75, false).unwrap();
    assert_eq!(result.bytes, MP3);
    assert_eq!(result.seed, None);
    let decoded = crate::Audio::decode(&result.bytes).unwrap();
    assert_eq!(decoded.frames().len(), 24_000);
    assert!(crate::analysis::peak(decoded.frames()) > 0.1);
    elevenlabs(&url, KEY, "bottle tap", None, false, 0.3, true).unwrap();
    let requests = server.join().unwrap();
    for (request, format) in requests.iter().zip(["mp3_44100_128", "wav_44100"]) {
        assert_eq!(
            request.line,
            format!("POST /v1/sound-generation?output_format={format} HTTP/1.1")
        );
        assert_eq!(request.headers["xi-api-key"], KEY);
        assert_eq!(request.headers["content-type"], "application/json");
    }
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body,
        json!({"text":"rustling leaves","loop":true,"duration_seconds":3.5,"prompt_influence":0.75,"model_id":"eleven_text_to_sound_v3"})
    );
    let body: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(body["duration_seconds"], Value::Null);
    assert_eq!(body["loop"], false);
}

#[test]
fn provider_errors_explain_rejections_without_echoing_the_body_or_key() {
    for (status, field, code, reason) in [
        (401, "code", "invalid_api_key", "API key was rejected"),
        (402, "code", "bad_request", "insufficient credits"),
        (401, "status", "quota_exceeded", "insufficient credits"),
        (400, "code", "insufficient_credits", "insufficient credits"),
        (429, "code", "rate_limit_exceeded", "rate limited"),
    ] {
        let body = json!({"detail": {(field):code,"message":KEY}}).to_string();
        let (url, server) = serve(vec![Reply::new(status, body)]);
        let error = elevenlabs(&url, KEY, "snare", None, false, 0.3, false)
            .err()
            .unwrap();
        assert!(error.to_string().contains(&format!("HTTP {status}")));
        assert!(error.to_string().contains(reason));
        assert!(!format!("{error} {error:?}").contains(KEY));
        server.join().unwrap();
    }
    let (url, server) = serve(vec![
        started(),
        Reply::new(500, json!({"errors":[KEY]}).to_string()),
    ]);
    let error = stability(&url, KEY, text_settings(), Duration::ZERO)
        .err()
        .unwrap();
    assert!(error.to_string().contains("generation failed"));
    assert!(!format!("{error} {error:?}").contains(KEY));
    server.join().unwrap();
}

#[test]
fn stability_rejects_invalid_ids_status_and_finish_reasons() {
    for (replies, reason) in [
        (
            vec![Reply::new(202, format!(r#"{{"id":"../{KEY}"}}"#))],
            "invalid generation ID",
        ),
        (
            vec![
                started(),
                Reply::new(202, json!({"status":KEY}).to_string()),
            ],
            "unexpected generation status",
        ),
        (
            vec![
                started(),
                Reply::new(200, b"bad audio").header("finish-reason", KEY),
            ],
            "generation failed",
        ),
    ] {
        let (url, server) = serve(replies);
        let error = stability(&url, KEY, text_settings(), Duration::ZERO)
            .err()
            .unwrap();
        assert!(error.to_string().contains(reason));
        assert!(!format!("{error} {error:?}").contains(KEY));
        server.join().unwrap();
    }
}

#[test]
fn provider_redirects_stop_before_forwarding_credentials() {
    let (url, server) = serve(vec![Reply::new(307, b"").header("Location", "/somewhere")]);
    let error = elevenlabs(&url, KEY, "snare", None, false, 0.3, false)
        .err()
        .unwrap();
    assert!(error.to_string().contains("HTTP 307"));
    assert!(!format!("{error} {error:?}").contains(KEY));
    server.join().unwrap();
}

#[test]
fn stability_reads_seed_header_after_a_chunked_body() {
    let (url, server) = serve(vec![
        started(),
        Reply::new(200, b"4\r\ntest\r\n0\r\nSeed: 917\r\n\r\n")
            .header("Transfer-Encoding", "chunked"),
    ]);
    let result = stability(&url, KEY, text_settings(), Duration::ZERO).unwrap();
    assert_eq!(result.bytes, b"test");
    assert_eq!(result.seed, Some(917));
    server.join().unwrap();
}
