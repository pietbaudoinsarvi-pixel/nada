use super::*;
use crate::test_http::{JOB_ID, Reply, part, serve, serve_handler, started};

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
        None,
        |_, _| {},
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
    let result = elevenlabs(
        &url,
        KEY,
        "rustling leaves",
        Some(3.5),
        true,
        0.75,
        false,
        None,
        true,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.bytes, MP3);
    assert_eq!(result.seed, None);
    let decoded = crate::Audio::decode(&result.bytes).unwrap();
    assert_eq!(decoded.frames().len(), 24_000);
    assert!(crate::analysis::peak(decoded.frames()) > 0.1);
    elevenlabs(
        &url,
        KEY,
        "bottle tap",
        None,
        false,
        0.3,
        true,
        None,
        true,
        |_, _| {},
    )
    .unwrap();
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
        let error = elevenlabs(
            &url,
            KEY,
            "snare",
            None,
            false,
            0.3,
            false,
            None,
            true,
            |_, _| {},
        )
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
    let error = stability(&url, KEY, text_settings(), Duration::ZERO, None, |_, _| {})
        .err()
        .unwrap();
    assert!(error.to_string().contains("generation failed"));
    assert!(!format!("{error} {error:?}").contains(KEY));
    server.join().unwrap();

    // Non-secret provider error message IS included cleanly for debugging.
    let (url, server) = serve(vec![Reply::new(
        422,
        json!({"detail": {"message": "Duration exceeds model limit"}}).to_string(),
    )]);
    let error = elevenlabs(
        &url,
        KEY,
        "snare",
        None,
        false,
        0.3,
        false,
        None,
        true,
        |_, _| {},
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("Duration exceeds model limit"));
    server.join().unwrap();
}

#[test]
fn transient_http_errors_retry_and_recover() {
    let (url, server) = serve(vec![
        Reply::new(429, r#"{"detail":{"message":"slow down"}}"#),
        Reply::new(503, r#"{"message":"busy"}"#),
        Reply::new(200, MP3),
    ]);
    let result = elevenlabs(
        &url,
        KEY,
        "woodblock",
        Some(1.0),
        false,
        0.3,
        false,
        None,
        true,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.bytes, MP3);
    assert_eq!(server.join().unwrap().len(), 3);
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
        let error = stability(&url, KEY, text_settings(), Duration::ZERO, None, |_, _| {})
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
    let error = elevenlabs(
        &url,
        KEY,
        "snare",
        None,
        false,
        0.3,
        false,
        None,
        true,
        |_, _| {},
    )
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
    let result = stability(&url, KEY, text_settings(), Duration::ZERO, None, |_, _| {}).unwrap();
    assert_eq!(result.bytes, b"test");
    assert_eq!(result.seed, Some(917));
    server.join().unwrap();
}

#[test]
fn fal_queue_submits_polls_downloads_from_cdn_without_auth_header() {
    // Separate local CDN server to verify Authorization header is NEVER sent to CDN!
    let (cdn_url, cdn_server) = serve(vec![Reply::new(200, MP3)]);
    let cdn_audio_url = format!("{cdn_url}/media/out.mp3");

    let mut poll_step = 0_usize;
    let (queue_url, queue_server) = serve_handler(4, move |req, base| {
        if req.line == format!("POST /{FAL_DEFAULT_MODEL} HTTP/1.1") {
            assert_eq!(req.headers["authorization"], format!("Key {KEY}"));
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["prompt"], "metallic bow");
            assert_eq!(body["seconds_total"], 8.0);
            assert_eq!(body["num_inference_steps"], 8);
            assert_eq!(body["seed"], 42);
            Reply::new(
                200,
                json!({
                    "request_id": "req-123",
                    "status_url": format!("{base}/requests/req-123/status"),
                    "response_url": format!("{base}/requests/req-123"),
                    "cancel_url": format!("{base}/requests/req-123/cancel")
                })
                .to_string(),
            )
        } else if req.line == "GET /requests/req-123/status HTTP/1.1" {
            assert_eq!(req.headers["authorization"], format!("Key {KEY}"));
            poll_step += 1;
            let status = if poll_step == 1 {
                "IN_QUEUE"
            } else {
                "COMPLETED"
            };
            Reply::new(200, json!({"status": status}).to_string())
        } else if req.line == "GET /requests/req-123 HTTP/1.1" {
            assert_eq!(req.headers["authorization"], format!("Key {KEY}"));
            Reply::new(
                200,
                json!({
                    "audio_file": { "url": cdn_audio_url },
                    "seed": 42
                })
                .to_string(),
            )
        } else {
            panic!("Unexpected fal request: {}", req.line);
        }
    });

    let result = fal(
        &queue_url,
        KEY,
        FalAudio {
            prompt: "metallic bow",
            model: FAL_DEFAULT_MODEL,
            seconds: Some(8.0),
            seed: Some(42),
            steps: Some(8),
            cfg_scale: None,
            loop_audio: false,
            prompt_influence: None,
            source: None,
        },
        Duration::ZERO,
        None,
        |_, _| {},
    )
    .unwrap();

    assert_eq!(result.bytes, MP3);
    assert_eq!(result.seed, Some(42));
    queue_server.join().unwrap();

    let cdn_requests = cdn_server.join().unwrap();
    assert_eq!(cdn_requests.len(), 1);
    assert_eq!(cdn_requests[0].line, "GET /media/out.mp3 HTTP/1.1");
    assert!(
        !cdn_requests[0].headers.contains_key("authorization"),
        "Authorization header must NEVER be forwarded to CDN"
    );
}

#[test]
fn fal_cancel_sends_put_cancel_url_and_rejects_cross_origin_queue_urls() {
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let cancel_trigger = cancel.clone();
    let (queue_url, queue_server) = serve_handler(3, move |req, base| {
        if req.line.starts_with("POST /") {
            Reply::new(
                200,
                json!({
                    "request_id": "req-cancel",
                    "status_url": format!("{base}/requests/req-cancel/status"),
                    "response_url": format!("{base}/requests/req-cancel"),
                    "cancel_url": format!("{base}/requests/req-cancel/cancel")
                })
                .to_string(),
            )
        } else if req.line == "GET /requests/req-cancel/status HTTP/1.1" {
            cancel_trigger.store(true, Ordering::Relaxed);
            Reply::new(200, json!({"status": "IN_PROGRESS"}).to_string())
        } else if req.line == "PUT /requests/req-cancel/cancel HTTP/1.1" {
            assert_eq!(req.headers["authorization"], format!("Key {KEY}"));
            Reply::new(200, r#"{"status":"CANCELLED"}"#)
        } else {
            panic!("Unexpected request: {}", req.line);
        }
    });

    let err = fal(
        &queue_url,
        KEY,
        FalAudio {
            prompt: "cancel me",
            model: FAL_DEFAULT_MODEL,
            seconds: Some(4.0),
            seed: None,
            steps: None,
            cfg_scale: None,
            loop_audio: false,
            prompt_influence: None,
            source: None,
        },
        Duration::ZERO,
        Some(&cancel),
        |_, _| {},
    )
    .err()
    .unwrap();
    assert!(err.to_string().contains("cancelled"));
    let reqs = queue_server.join().unwrap();
    assert_eq!(reqs[2].line, "PUT /requests/req-cancel/cancel HTTP/1.1");

    // Cross-origin status_url must be rejected BEFORE sending Authorization header.
    let (evil_url, evil_server) = serve(vec![Reply::new(
        200,
        json!({
            "request_id": "req-evil",
            "status_url": "https://evil.example/steal-key",
            "response_url": "https://evil.example/resp"
        })
        .to_string(),
    )]);
    let err = fal(
        &evil_url,
        KEY,
        FalAudio {
            prompt: "probe",
            model: FAL_DEFAULT_MODEL,
            seconds: Some(2.0),
            seed: None,
            steps: None,
            cfg_scale: None,
            loop_audio: false,
            prompt_influence: None,
            source: None,
        },
        Duration::ZERO,
        None,
        |_, _| {},
    )
    .err()
    .unwrap();
    assert!(err.to_string().contains("unexpected host"));
    assert!(!err.to_string().contains(KEY));
    evil_server.join().unwrap();

    // CDN redirect must stop without following.
    let (cdn_url, cdn_server) = serve(vec![
        Reply::new(302, b"").header("Location", "http://127.0.0.1:9/redirected"),
    ]);
    let (q2_url, q2_server) = serve_handler(3, move |req, base| {
        if req.line.starts_with("POST /") {
            Reply::new(
                200,
                json!({
                    "request_id": "r2",
                    "status_url": format!("{base}/r2/status"),
                    "response_url": format!("{base}/r2")
                })
                .to_string(),
            )
        } else if req.line.ends_with("/status HTTP/1.1") {
            Reply::new(200, r#"{"status":"COMPLETED"}"#)
        } else {
            Reply::new(
                200,
                json!({"audio_file": {"url": format!("{cdn_url}/file.wav")}}).to_string(),
            )
        }
    });
    let err = fal(
        &q2_url,
        KEY,
        FalAudio {
            prompt: "redirect test",
            model: FAL_DEFAULT_MODEL,
            seconds: Some(2.0),
            seed: None,
            steps: None,
            cfg_scale: None,
            loop_audio: false,
            prompt_influence: None,
            source: None,
        },
        Duration::ZERO,
        None,
        |_, _| {},
    )
    .err()
    .unwrap();
    assert!(err.to_string().contains("HTTP 302"));
    q2_server.join().unwrap();
    cdn_server.join().unwrap();
}

#[test]
fn same_origin_blocks_userinfo_and_normalizes_default_ports() {
    assert!(same_origin(
        "https://queue.fal.run",
        "https://queue.fal.run:443/requests/1"
    ));
    assert!(!same_origin(
        "https://queue.fal.run",
        "https://queue.fal.run@evil.example/requests/1"
    ));
    assert!(!same_origin(
        "https://queue.fal.run",
        "https://queue.fal.run\\@evil.example/requests/1"
    ));
    assert!(!same_origin(
        "https://queue.fal.run",
        "http://queue.fal.run/requests/1"
    ));

    // FastAPI/Pydantic array error details are extracted cleanly and sanitized.
    let body = json!({"detail": [{"loc": ["body", "seconds_total"], "msg": "must be <= 47"}]});
    assert_eq!(extract_error_text(&body, KEY), "must be <= 47");
    let leaked = json!({"detail": [{"msg": format!("invalid key {KEY}")}]});
    assert_eq!(extract_error_text(&leaked, KEY), "");
}
