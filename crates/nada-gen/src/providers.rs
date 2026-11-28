use crate::Result;
use minreq::{Request, ResponseLazy};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const STABILITY_URL: &str = "https://api.stability.ai/v2beta";
pub(crate) const ELEVENLABS_URL: &str = "https://api.elevenlabs.io";
pub(crate) const STABILITY_MODEL: &str = "stable-audio-3";
pub(crate) const ELEVENLABS_MODEL: &str = "eleven_text_to_sound_v3";
pub(crate) const MAX_SEED: u32 = u32::MAX - 1;
const MAX_RESPONSE: u64 = 160 * 1024 * 1024;
const MAX_JSON: u64 = 16 * 1024;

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

pub(crate) fn stability(
    base: &str,
    key: &str,
    settings: StableAudio<'_>,
    poll_interval: Duration,
) -> Result<ProviderAudio> {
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
    let request = minreq::post(format!("{base}/audio/stable-audio/{operation}"))
        .with_header("Authorization", &auth)
        .with_header("Accept", "audio/*")
        .with_header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .with_body(body);
    let response = send(request, provider)?;
    if response.status_code != 202 {
        return Err(status_error(response, provider, "start the generation"));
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
    loop {
        let request = minreq::get(&url)
            .with_header("Authorization", &auth)
            .with_header("Accept", "audio/*");
        let mut response = send(request, provider)?;
        match response.status_code {
            200 => {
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
            _ => return Err(status_error(response, provider, "retrieve the generation")),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining <= poll_interval {
            return Err("Stability generation timed out while waiting for audio".into());
        }
        thread::sleep(poll_interval);
    }
}

fn text_part(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) -> io::Result<()> {
    write!(
        body,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
    )
}

pub(crate) fn elevenlabs(
    base: &str,
    key: &str,
    prompt: &str,
    seconds: Option<f64>,
    loop_audio: bool,
    prompt_influence: f32,
    wav: bool,
) -> Result<ProviderAudio> {
    let format = if wav { "wav_44100" } else { "mp3_44100_128" };
    let provider = "ElevenLabs";
    let request = minreq::post(format!("{base}/v1/sound-generation?output_format={format}"))
        .with_header("xi-api-key", key)
        .with_header("Content-Type", "application/json")
        .with_body(serde_json::to_vec(&json!({
            "text": prompt,
            "loop": loop_audio,
            "duration_seconds": seconds,
            "prompt_influence": f64::from(prompt_influence),
            "model_id": ELEVENLABS_MODEL,
        }))?);
    let mut response = send(request, provider)?;
    if response.status_code != 200 {
        return Err(status_error(response, provider, "generate audio"));
    }
    Ok(ProviderAudio {
        bytes: read_audio(&mut response, provider)?,
        seed: None,
    })
}

fn send(request: Request, provider: &str) -> Result<ResponseLazy> {
    // minreq's logging feature stays disabled, and redirects cannot forward credentials.
    request.with_follow_redirects(false).with_timeout(90).send_lazy().map_err(|error| {
        let detail = if matches!(error, minreq::Error::IoError(ref io) if io.kind() == io::ErrorKind::TimedOut) {
            "request timed out"
        } else {
            "could not complete the HTTP request"
        };
        format!("{provider} {detail}").into()
    })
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

fn status_error(response: ResponseLazy, provider: &str, operation: &str) -> crate::Error {
    let status = response.status_code;
    let body = read_json(response);
    let detail = &body["detail"];
    let quota = [
        body["name"].as_str(),
        detail["code"].as_str(),
        detail["status"].as_str(),
    ]
    .into_iter()
    .flatten()
    .any(|code| {
        matches!(
            code,
            "quota_exceeded" | "insufficient_credits" | "insufficient_balance"
        )
    });
    let detail = if quota || status == 402 || detail["type"] == "payment_required" {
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
    format!("{provider} could not {operation} (HTTP {status}, {detail})").into()
}

#[cfg(test)]
mod tests;
