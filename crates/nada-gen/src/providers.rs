use crate::Result;
use crate::b64;
use minreq::{Request, ResponseLazy};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const STABILITY_URL: &str = "https://api.stability.ai/v2beta";
pub(crate) const ELEVENLABS_URL: &str = "https://api.elevenlabs.io";
pub(crate) const FAL_URL: &str = "https://queue.fal.run";

pub(crate) const STABILITY_MODEL: &str = "stable-audio-3";
pub(crate) const ELEVENLABS_MODEL: &str = "eleven_text_to_sound_v3";
pub const FAL_DEFAULT_MODEL: &str = "fal-ai/stable-audio-25";
pub const FAL_AUDIO_TO_AUDIO_MODEL: &str = "fal-ai/stable-audio-25/audio-to-audio";

pub(crate) const MAX_SEED: u32 = u32::MAX - 1;
const MAX_RESPONSE: u64 = 160 * 1024 * 1024;
const MAX_JSON: u64 = 64 * 1024;
const MAX_TRANSIENT_RETRIES: usize = 2;

pub(crate) struct ProviderAudio {
    pub(crate) bytes: Vec<u8>,
    pub(crate) seed: Option<u32>,
}

pub(crate) struct StableAudio<'a> {
    pub(crate) prompt: &'a str,
    pub(crate) seconds: f64,
    pub(crate) seed: u32,
    pub(crate) steps: u8,
    pub(crate) cfg_scale: f32,
    pub(crate) source: Option<(&'a [u8], f32)>,
}

pub(crate) struct FalAudio<'a> {
    pub(crate) prompt: &'a str,
    pub(crate) model: &'a str,
    pub(crate) seconds: Option<f64>,
    pub(crate) seed: Option<u32>,
    pub(crate) steps: Option<u8>,
    pub(crate) cfg_scale: Option<f32>,
    pub(crate) loop_audio: bool,
    pub(crate) prompt_influence: Option<f32>,
    pub(crate) source: Option<(&'a [u8], f32)>,
}

pub(crate) fn validate_fal_model(model: &str) -> Result<()> {
    let trimmed = model.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.contains("..")
        || trimmed.contains("//")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
    {
        return Err("Invalid fal.ai model identifier".into());
    }
    Ok(())
}

pub(crate) fn stability(
    base: &str,
    key: &str,
    settings: StableAudio<'_>,
    poll_interval: Duration,
    cancel: Option<&AtomicBool>,
    mut on_progress: impl FnMut(&str, Option<f32>),
) -> Result<ProviderAudio> {
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "Could not create a multipart boundary")?;
    let boundary = format!("nada-{:032x}", u128::from_ne_bytes(random));
    let audio = settings.source.map_or(&[][..], |(bytes, _)| bytes);
    let mut body = Vec::with_capacity(audio.len() + settings.prompt.len() + 2048);
    for (name, value) in [
        ("prompt", settings.prompt.to_owned()),
        ("duration", settings.seconds.to_string()),
        ("seed", settings.seed.to_string()),
        ("steps", settings.steps.to_string()),
        ("cfg_scale", settings.cfg_scale.to_string()),
        ("output_format", "wav".into()),
        ("model", STABILITY_MODEL.into()),
    ] {
        text_part(&mut body, &boundary, name, &value)?;
    }
    let operation = if let Some((_, strength)) = settings.source {
        text_part(&mut body, &boundary, "strength", &strength.to_string())?;
        write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"source.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )?;
        body.extend_from_slice(audio);
        body.extend_from_slice(b"\r\n");
        "audio-to-audio"
    } else {
        "text-to-audio"
    };
    write!(body, "--{boundary}--\r\n")?;

    let provider = "Stability";
    let auth = format!("Bearer {key}");
    let submit_url = format!("{base}/audio/stable-audio/{operation}");
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let fast_mode = poll_interval.is_zero();

    on_progress("Submitting to Stability", Some(0.05));
    let response = send_with_retries(
        || {
            minreq::post(&submit_url)
                .with_header("Authorization", &auth)
                .with_header("Accept", "audio/*")
                .with_header("Content-Type", &content_type)
                .with_body(body.clone())
        },
        provider,
        "start the generation",
        key,
        cancel,
        fast_mode,
    )?;
    if response.status_code != 202 {
        return Err(status_error(
            response,
            provider,
            "start the generation",
            key,
        ));
    }
    let json = read_json(response);
    let id = json["id"]
        .as_str()
        .filter(|id| {
            id.len() == 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or("Stability returned an invalid generation ID")?;

    let deadline = Instant::now() + Duration::from_secs(20 * 60);
    let url = format!("{base}/audio/results/{id}");
    // Adaptive backoff: 1.5s, 2.0s, 2.5s, 3.0s, 3.5s, capped at 4.0s (or 0 in tests).
    const BACKOFF_MS: [u64; 6] = [1500, 2000, 2500, 3000, 3500, 4000];
    let mut poll_index = 0_usize;

    loop {
        if is_cancelled(cancel) {
            return Err("Generation cancelled".into());
        }
        on_progress("Waiting for Stability audio", None);
        let mut response = send_with_retries(
            || {
                minreq::get(&url)
                    .with_header("Authorization", &auth)
                    .with_header("Accept", "audio/*")
            },
            provider,
            "retrieve the generation",
            key,
            cancel,
            fast_mode,
        )?;
        match response.status_code {
            200 => {
                if is_cancelled(cancel) {
                    return Err("Generation cancelled".into());
                }
                on_progress("Downloading Stability audio", Some(0.9));
                let bytes = read_audio(&mut response, provider)?;
                if header(&response, "finish-reason").is_some_and(|reason| reason != "SUCCESS") {
                    return Err("Stability generation failed".into());
                }
                let seed = header(&response, "seed")
                    .or_else(|| header(&response, "x-seed"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    .filter(|seed| (1..=MAX_SEED).contains(seed))
                    .or_else(|| (settings.seed != 0).then_some(settings.seed));
                return Ok(ProviderAudio { bytes, seed });
            }
            202 => {
                if read_json(response)["status"] != "in-progress" {
                    return Err("Stability returned an unexpected generation status".into());
                }
            }
            _ => {
                return Err(status_error(
                    response,
                    provider,
                    "retrieve the generation",
                    key,
                ));
            }
        }
        let delay = if fast_mode {
            Duration::ZERO
        } else {
            Duration::from_millis(BACKOFF_MS[poll_index.min(BACKOFF_MS.len() - 1)])
        };
        poll_index = poll_index.saturating_add(1);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining <= delay && !fast_mode {
            return Err("Stability generation timed out while waiting for audio".into());
        }
        sleep_interruptible(delay, cancel)?;
    }
}

fn text_part(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) -> io::Result<()> {
    write!(
        body,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn elevenlabs(
    base: &str,
    key: &str,
    prompt: &str,
    seconds: Option<f64>,
    loop_audio: bool,
    prompt_influence: f32,
    wav: bool,
    cancel: Option<&AtomicBool>,
    fast_mode: bool,
    mut on_progress: impl FnMut(&str, Option<f32>),
) -> Result<ProviderAudio> {
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    let format = if wav { "wav_44100" } else { "mp3_44100_128" };
    let provider = "ElevenLabs";
    let url = format!("{base}/v1/sound-generation?output_format={format}");
    let body = serde_json::to_vec(&json!({
        "text": prompt,
        "loop": loop_audio,
        "duration_seconds": seconds,
        "prompt_influence": f64::from(prompt_influence),
        "model_id": ELEVENLABS_MODEL,
    }))?;
    on_progress("Generating with ElevenLabs", Some(0.2));
    let mut response = send_with_retries(
        || {
            minreq::post(&url)
                .with_header("xi-api-key", key)
                .with_header("Content-Type", "application/json")
                .with_body(body.clone())
        },
        provider,
        "generate audio",
        key,
        cancel,
        fast_mode,
    )?;
    if response.status_code != 200 {
        return Err(status_error(response, provider, "generate audio", key));
    }
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    on_progress("Downloading ElevenLabs audio", Some(0.9));
    Ok(ProviderAudio {
        bytes: read_audio(&mut response, provider)?,
        seed: None,
    })
}

pub(crate) fn fal(
    base: &str,
    key: &str,
    settings: FalAudio<'_>,
    poll_interval: Duration,
    cancel: Option<&AtomicBool>,
    mut on_progress: impl FnMut(&str, Option<f32>),
) -> Result<ProviderAudio> {
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    validate_fal_model(settings.model)?;
    let provider = "fal.ai";
    let auth = format!("Key {key}");
    let base_trimmed = base.trim_end_matches('/');
    let submit_url = format!("{base_trimmed}/{}", settings.model.trim());
    let fast_mode = poll_interval.is_zero();

    let payload = if settings.model.to_ascii_lowercase().contains("elevenlabs") {
        let mut obj = serde_json::Map::new();
        obj.insert("text".into(), json!(settings.prompt));
        obj.insert("loop".into(), json!(settings.loop_audio));
        if let Some(secs) = settings.seconds {
            obj.insert("duration_seconds".into(), json!(secs));
        }
        if let Some(infl) = settings.prompt_influence {
            obj.insert("prompt_influence".into(), json!(f64::from(infl)));
        }
        Value::Object(obj)
    } else {
        let mut obj = serde_json::Map::new();
        obj.insert("prompt".into(), json!(settings.prompt));
        if let Some(secs) = settings.seconds {
            obj.insert("seconds_total".into(), json!(secs));
        }
        if let Some(steps) = settings.steps {
            obj.insert("num_inference_steps".into(), json!(steps));
        }
        if let Some(seed) = settings.seed.filter(|&s| s > 0) {
            obj.insert("seed".into(), json!(seed));
        }
        if let Some(cfg) = settings.cfg_scale {
            obj.insert("guidance_scale".into(), json!(f64::from(cfg)));
        }
        if let Some((wav_bytes, strength)) = settings.source {
            let data_uri = format!("data:audio/wav;base64,{}", b64::encode(wav_bytes));
            obj.insert("audio_url".into(), json!(data_uri));
            obj.insert("strength".into(), json!(f64::from(strength)));
        }
        Value::Object(obj)
    };
    let body = serde_json::to_vec(&payload)?;

    on_progress("Submitting to fal.ai", Some(0.05));
    let submit_resp = send_with_retries(
        || {
            minreq::post(&submit_url)
                .with_header("Authorization", &auth)
                .with_header("Content-Type", "application/json")
                .with_body(body.clone())
        },
        provider,
        "submit the generation",
        key,
        cancel,
        fast_mode,
    )?;
    if !(200..=202).contains(&submit_resp.status_code) {
        return Err(status_error(
            submit_resp,
            provider,
            "submit the generation",
            key,
        ));
    }
    let queued = read_json(submit_resp);
    let status_url = queued["status_url"]
        .as_str()
        .ok_or("fal.ai queue response is missing status_url")?
        .to_owned();
    let response_url = queued["response_url"]
        .as_str()
        .ok_or("fal.ai queue response is missing response_url")?
        .to_owned();
    let cancel_url = queued["cancel_url"].as_str().map(str::to_owned);

    if !same_origin(base_trimmed, &status_url) || !same_origin(base_trimmed, &response_url) {
        return Err("fal.ai returned a queue URL on an unexpected host".into());
    }
    if let Some(ref curl) = cancel_url
        && !same_origin(base_trimmed, curl)
    {
        return Err("fal.ai returned a cancel URL on an unexpected host".into());
    }

    let deadline = Instant::now() + Duration::from_secs(15 * 60);
    // Adaptive backoff: 1s -> 2s -> 3s (or 0 in tests).
    const BACKOFF_MS: [u64; 3] = [1000, 2000, 3000];
    let mut poll_index = 0_usize;

    let cancel_on_server = |cancel_url: Option<&str>| {
        if let Some(url) = cancel_url {
            let _ = minreq::put(url)
                .with_header("Authorization", &auth)
                .with_follow_redirects(false)
                .with_timeout(10)
                .send_lazy();
        }
    };

    loop {
        if is_cancelled(cancel) {
            cancel_on_server(cancel_url.as_deref());
            return Err("Generation cancelled".into());
        }
        on_progress("Waiting in fal.ai queue", None);
        let status_resp = send_with_retries(
            || minreq::get(&status_url).with_header("Authorization", &auth),
            provider,
            "check generation status",
            key,
            cancel,
            fast_mode,
        )?;
        if !(200..=202).contains(&status_resp.status_code) {
            return Err(status_error(
                status_resp,
                provider,
                "check generation status",
                key,
            ));
        }
        let status_json = read_json(status_resp);
        match status_json["status"].as_str() {
            Some("COMPLETED") => break,
            Some("IN_QUEUE" | "IN_PROGRESS") => {}
            Some("FAILED") => {
                let reason = extract_error_text(&status_json, key);
                return Err(if reason.is_empty() {
                    "fal.ai generation failed".into()
                } else {
                    format!("fal.ai generation failed ({reason})").into()
                });
            }
            _ => return Err("fal.ai returned an unexpected queue status".into()),
        }
        let delay = if fast_mode {
            Duration::ZERO
        } else {
            Duration::from_millis(BACKOFF_MS[poll_index.min(BACKOFF_MS.len() - 1)])
        };
        poll_index = poll_index.saturating_add(1);
        if !fast_mode && deadline.saturating_duration_since(Instant::now()) <= delay {
            cancel_on_server(cancel_url.as_deref());
            return Err("fal.ai generation timed out while waiting in queue".into());
        }
        if sleep_interruptible(delay, cancel).is_err() {
            cancel_on_server(cancel_url.as_deref());
            return Err("Generation cancelled".into());
        }
    }

    if is_cancelled(cancel) {
        cancel_on_server(cancel_url.as_deref());
        return Err("Generation cancelled".into());
    }
    on_progress("Fetching fal.ai result", Some(0.8));
    let result_resp = send_with_retries(
        || minreq::get(&response_url).with_header("Authorization", &auth),
        provider,
        "fetch generation result",
        key,
        cancel,
        fast_mode,
    )?;
    if result_resp.status_code != 200 {
        return Err(status_error(
            result_resp,
            provider,
            "fetch generation result",
            key,
        ));
    }
    let result_json = read_json(result_resp);
    let audio_url = result_json["audio_file"]["url"]
        .as_str()
        .or_else(|| result_json["audio"]["url"].as_str())
        .or_else(|| result_json["response"]["audio_file"]["url"].as_str())
        .or_else(|| result_json["response"]["audio"]["url"].as_str())
        .ok_or("fal.ai result did not contain an audio URL")?
        .to_owned();
    let allowed_scheme = if base_trimmed.starts_with("https://") {
        audio_url.starts_with("https://")
    } else {
        audio_url.starts_with("https://") || audio_url.starts_with("http://")
    };
    if !allowed_scheme {
        return Err("fal.ai returned an unsupported audio download URL".into());
    }
    let seed = result_json["seed"]
        .as_u64()
        .or_else(|| result_json["response"]["seed"].as_u64())
        .and_then(|s| u32::try_from(s).ok())
        .filter(|s| (1..=MAX_SEED).contains(s))
        .or_else(|| settings.seed.filter(|&s| s > 0));

    // Security: NEVER send Authorization header to external CDN URLs, and do not follow redirects.
    on_progress("Downloading fal.ai audio", Some(0.9));
    let mut download_resp = send_with_retries(
        || minreq::get(&audio_url),
        provider,
        "download generated audio",
        key,
        cancel,
        fast_mode,
    )?;
    if download_resp.status_code != 200 {
        return Err(status_error(
            download_resp,
            provider,
            "download generated audio",
            key,
        ));
    }
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    let bytes = read_audio(&mut download_resp, provider)?;
    Ok(ProviderAudio { bytes, seed })
}

fn is_transient_status(code: u16) -> bool {
    matches!(code, 429 | 502 | 503 | 504)
}

fn send_with_retries(
    make_request: impl Fn() -> Request,
    provider: &str,
    operation: &str,
    secret: &str,
    cancel: Option<&AtomicBool>,
    fast_mode: bool,
) -> Result<ResponseLazy> {
    let mut last_http_error: Option<crate::Error> = None;
    for attempt in 0..=MAX_TRANSIENT_RETRIES {
        if is_cancelled(cancel) {
            return Err("Generation cancelled".into());
        }
        match send(make_request(), provider) {
            Ok(response) => {
                if is_transient_status(response.status_code) && attempt < MAX_TRANSIENT_RETRIES {
                    last_http_error = Some(status_error(response, provider, operation, secret));
                    let backoff = if fast_mode {
                        Duration::ZERO
                    } else {
                        Duration::from_millis(500 * (attempt as u64 + 1))
                    };
                    sleep_interruptible(backoff, cancel)?;
                    continue;
                }
                return Ok(response);
            }
            Err(err) => {
                if let Some(http_err) = last_http_error {
                    return Err(http_err);
                }
                return Err(err);
            }
        }
    }
    Err(last_http_error.unwrap_or_else(|| format!("{provider} request failed").into()))
}

fn send(request: Request, provider: &str) -> Result<ResponseLazy> {
    // minreq's logging feature stays disabled, and redirects cannot forward credentials.
    request
        .with_follow_redirects(false)
        .with_timeout(90)
        .send_lazy()
        .map_err(|error| {
            let detail = if matches!(error, minreq::Error::IoError(ref io) if io.kind() == io::ErrorKind::TimedOut) {
                "request timed out"
            } else {
                "could not complete the HTTP request"
            };
            format!("{provider} {detail}").into()
        })
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn sleep_interruptible(duration: Duration, cancel: Option<&AtomicBool>) -> Result<()> {
    if duration.is_zero() {
        return if is_cancelled(cancel) {
            Err("Generation cancelled".into())
        } else {
            Ok(())
        };
    }
    let end = Instant::now() + duration;
    loop {
        if is_cancelled(cancel) {
            return Err("Generation cancelled".into());
        }
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

fn origin(url: &str) -> Option<(&str, &str, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default_port = if scheme.eq_ignore_ascii_case("https") {
        443
    } else if scheme.eq_ignore_ascii_case("http") {
        80
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().ok()?,
            None if after.is_empty() => default_port,
            None => return None,
        };
        (host, port)
    } else if let Some((host, p)) = authority.rsplit_once(':') {
        (host, p.parse::<u16>().ok()?)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, port))
}

fn same_origin(base: &str, target: &str) -> bool {
    let Some((b_scheme, b_host, b_port)) = origin(base) else {
        return false;
    };
    let Some((t_scheme, t_host, t_port)) = origin(target) else {
        return false;
    };
    b_scheme.eq_ignore_ascii_case(t_scheme)
        && b_host.eq_ignore_ascii_case(t_host)
        && b_port == t_port
}

fn header<'a>(response: &'a ResponseLazy, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn read_json(response: ResponseLazy) -> Value {
    let mut bytes = Vec::new();
    if response.take(MAX_JSON + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_JSON
    {
        return Value::Null;
    }
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn read_audio(response: &mut ResponseLazy, provider: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| format!("{provider} audio download did not finish"))?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(format!("{provider} audio response was too large").into());
    }
    Ok(bytes)
}

fn sanitize_error_text(raw: &str, secret: &str) -> String {
    if !secret.is_empty() && raw.contains(secret) {
        return String::new();
    }
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(180)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_error_text(body: &Value, secret: &str) -> String {
    let candidate = body["detail"]["message"]
        .as_str()
        .or_else(|| body["detail"].as_str())
        .or_else(|| {
            body["detail"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|item| {
                    item["msg"]
                        .as_str()
                        .or_else(|| item["message"].as_str())
                        .or_else(|| item.as_str())
                })
        })
        .or_else(|| body["message"].as_str())
        .or_else(|| body["error"]["message"].as_str())
        .or_else(|| body["error"].as_str())
        .or_else(|| {
            body["errors"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
        });
    candidate
        .map(|text| sanitize_error_text(text, secret))
        .unwrap_or_default()
}

fn status_error(
    response: ResponseLazy,
    provider: &str,
    operation: &str,
    secret: &str,
) -> crate::Error {
    let status = response.status_code;
    let body = read_json(response);
    let detail_obj = &body["detail"];
    let quota = [
        body["name"].as_str(),
        detail_obj["code"].as_str(),
        detail_obj["status"].as_str(),
    ]
    .into_iter()
    .flatten()
    .any(|code| {
        matches!(
            code,
            "quota_exceeded" | "insufficient_credits" | "insufficient_balance"
        )
    });
    let reason = if quota || status == 402 || detail_obj["type"] == "payment_required" {
        "insufficient credits or generation quota"
    } else {
        match status {
            400 => "invalid request parameters",
            401 => "the API key was rejected",
            403 => "access denied or generation blocked by moderation",
            404 => "generation does not exist or has expired",
            413 => "audio upload is too large",
            422 => "provider could not process the prompt or audio",
            429 => "rate limited, try again later",
            500..=599 => "generation failed on the provider",
            _ => "unexpected HTTP response",
        }
    };
    let extra = extract_error_text(&body, secret);
    if extra.is_empty() {
        format!("{provider} could not {operation} (HTTP {status}, {reason})").into()
    } else {
        format!("{provider} could not {operation} (HTTP {status}, {reason}: {extra})").into()
    }
}

#[cfg(test)]
mod tests;
