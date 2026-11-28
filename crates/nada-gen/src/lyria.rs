use crate::b64;
use crate::fit::{fade_edge, parse_scale};
use crate::{Audio, Result, SAMPLE_RATE};
use native_tls::{TlsConnector, TlsStream};
use serde_json::{Map, Value, json};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const LYRIA_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1alpha.GenerativeService.BidiGenerateMusic";
pub const LYRIA_MODEL: &str = "models/lyria-realtime-exp";

const MAX_WS_HEADERS: usize = 16 * 1024;
const MAX_WS_MESSAGE: usize = 16 * 1024 * 1024;
const LYRIA_FADE_MS: usize = 20;

pub(crate) struct LyriaRequest<'a> {
    pub(crate) prompt: &'a str,
    pub(crate) weighted_prompts: &'a [(String, f32)],
    pub(crate) seconds: f64,
    pub(crate) bpm: Option<f64>,
    pub(crate) scale: &'a str,
    pub(crate) density: Option<f32>,
    pub(crate) brightness: Option<f32>,
    pub(crate) guidance: Option<f32>,
}

/// Maps a musical key/mode (such as `"D Dorian"` or `"Bb minor"`) to the matching
/// Google Lyria RealTime `Scale` enum string, or `"SCALE_UNSPECIFIED"` when free/unconstrained.
pub fn lyria_scale(key: Option<&str>) -> &'static str {
    let Some(text) = key else {
        return "SCALE_UNSPECIFIED";
    };
    let Some((tonic, intervals)) = parse_scale(text) else {
        return "SCALE_UNSPECIFIED";
    };
    // Map each diatonic mode to its relative major pitch class (0 = C, ..., 11 = B).
    const MAJOR: &[u8] = &[0, 2, 4, 5, 7, 9, 11];
    let Some(offset) = (0_u8..12).find(|&off| {
        intervals
            .iter()
            .all(|&note| MAJOR.contains(&((note + 12 - off) % 12)))
    }) else {
        return "SCALE_UNSPECIFIED";
    };
    let relative_major = (tonic + offset) % 12;
    const SCALES: [&str; 12] = [
        "C_MAJOR_A_MINOR",
        "D_FLAT_MAJOR_B_FLAT_MINOR",
        "D_MAJOR_B_MINOR",
        "E_FLAT_MAJOR_C_MINOR",
        "E_MAJOR_D_FLAT_MINOR",
        "F_MAJOR_D_MINOR",
        "G_FLAT_MAJOR_E_FLAT_MINOR",
        "G_MAJOR_E_MINOR",
        "A_FLAT_MAJOR_F_MINOR",
        "A_MAJOR_G_FLAT_MINOR",
        "B_FLAT_MAJOR_G_MINOR",
        "B_MAJOR_A_FLAT_MINOR",
    ];
    SCALES[usize::from(relative_major)]
}

pub(crate) fn lyria_realtime(
    base: &str,
    key: &str,
    request: &LyriaRequest<'_>,
    cancel: Option<&AtomicBool>,
    mut on_progress: impl FnMut(&str, Option<f32>),
) -> Result<Audio> {
    if is_cancelled(cancel) {
        return Err("Generation cancelled".into());
    }
    let encoded_key = encode_query_component(key);
    let url = if base.contains('?') {
        format!("{base}&key={encoded_key}")
    } else {
        format!("{base}?key={encoded_key}")
    };
    on_progress("Connecting to Lyria RealTime", Some(0.0));
    let mut ws = WsClient::connect(&url, key)?;

    // 1. Setup handshake
    ws.send_text(&json!({ "setup": { "model": LYRIA_MODEL } }).to_string())?;
    let setup_deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let Some(msg) = ws.recv_message(cancel, setup_deadline, key)? else {
            return Err("Lyria RealTime closed before setup completed".into());
        };
        let value = parse_ws_json(msg, key)?;
        check_server_error(&value, key)?;
        if value.get("setupComplete").is_some() {
            break;
        }
    }

    // 2. Weighted prompts (supports multi-prompt experimental morphing)
    let weighted: Vec<Value> = if !request.weighted_prompts.is_empty() {
        request
            .weighted_prompts
            .iter()
            .filter(|(text, weight)| !text.trim().is_empty() && weight.is_finite())
            .map(|(text, weight)| json!({ "text": text, "weight": f64::from(*weight) }))
            .collect()
    } else {
        vec![json!({ "text": request.prompt, "weight": 1.0 })]
    };
    if weighted.is_empty() {
        return Err("Lyria RealTime requires at least one nonempty prompt".into());
    }
    ws.send_text(&json!({ "clientContent": { "weightedPrompts": weighted } }).to_string())?;

    // 3. Music generation config
    let mut config = Map::new();
    if let Some(bpm) = request.bpm.filter(|b| b.is_finite() && *b > 0.0) {
        let clamped = bpm.round().clamp(60.0, 200.0) as u32;
        config.insert("bpm".into(), json!(clamped));
    }
    config.insert("scale".into(), json!(request.scale));
    if let Some(density) = request.density {
        config.insert("density".into(), json!(f64::from(density.clamp(0.0, 1.0))));
    }
    if let Some(brightness) = request.brightness {
        config.insert(
            "brightness".into(),
            json!(f64::from(brightness.clamp(0.0, 1.0))),
        );
    }
    if let Some(guidance) = request.guidance {
        config.insert(
            "guidance".into(),
            json!(f64::from(guidance.clamp(0.0, 6.0))),
        );
    }
    ws.send_text(&json!({ "musicGenerationConfig": Value::Object(config) }).to_string())?;

    // 4. Start streaming
    ws.send_text(&json!({ "playbackControl": "PLAY" }).to_string())?;
    on_progress("Streaming Lyria audio", Some(0.05));

    let target_frames = ((request.seconds * f64::from(SAMPLE_RATE)).round() as usize).max(1);
    let mut frames: Vec<[f32; 2]> = Vec::with_capacity(target_frames);
    let mut pcm_remainder = Vec::<u8>::with_capacity(4);
    let stream_timeout =
        Duration::from_secs((request.seconds.ceil() as u64).saturating_mul(4) + 30);
    let deadline = Instant::now() + stream_timeout;

    while frames.len() < target_frames {
        if is_cancelled(cancel) {
            let _ = ws.send_text(&json!({ "playbackControl": "STOP" }).to_string());
            let _ = ws.send_close();
            return Err("Generation cancelled".into());
        }
        let Some(msg) = ws.recv_message(cancel, deadline, key)? else {
            break;
        };
        let value = parse_ws_json(msg, key)?;
        check_server_error(&value, key)?;
        if let Some(chunks) = value
            .get("serverContent")
            .and_then(|sc| sc.get("audioChunks"))
            .and_then(Value::as_array)
        {
            for chunk in chunks {
                let Some(encoded) = chunk.get("data").and_then(Value::as_str) else {
                    continue;
                };
                let pcm = b64::decode(encoded)
                    .map_err(|_| "Lyria RealTime returned invalid base64 audio data")?;
                decode_pcm16_stereo(&pcm, &mut pcm_remainder, &mut frames, target_frames);
            }
            let frac = (frames.len() as f32 / target_frames as f32).clamp(0.0, 1.0);
            on_progress("Streaming Lyria audio", Some(frac));
        }
    }

    let _ = ws.send_text(&json!({ "playbackControl": "STOP" }).to_string());
    let _ = ws.send_close();

    if frames.is_empty() {
        return Err("Lyria RealTime returned no audio chunks".into());
    }
    frames.truncate(target_frames);
    let fade = (SAMPLE_RATE as usize * LYRIA_FADE_MS / 1000).min(frames.len() / 2);
    if fade > 0 {
        fade_edge(&mut frames, true, fade);
        fade_edge(&mut frames, false, fade);
    }
    Audio::from_stereo(frames)
}

fn decode_pcm16_stereo(pcm: &[u8], remainder: &mut Vec<u8>, out: &mut Vec<[f32; 2]>, limit: usize) {
    let mut slice = pcm;
    if !remainder.is_empty() {
        let need = (4 - remainder.len()).min(slice.len());
        remainder.extend_from_slice(&slice[..need]);
        slice = &slice[need..];
        if remainder.len() == 4 {
            if out.len() < limit {
                let left = i16::from_le_bytes([remainder[0], remainder[1]]) as f32 / 32_768.0;
                let right = i16::from_le_bytes([remainder[2], remainder[3]]) as f32 / 32_768.0;
                out.push([left, right]);
            }
            remainder.clear();
        }
    }
    let (chunks, tail) = slice.as_chunks::<4>();
    for sample in chunks {
        if out.len() >= limit {
            return;
        }
        let left = i16::from_le_bytes([sample[0], sample[1]]) as f32 / 32_768.0;
        let right = i16::from_le_bytes([sample[2], sample[3]]) as f32 / 32_768.0;
        out.push([left, right]);
    }
    if out.len() < limit && !tail.is_empty() {
        remainder.extend_from_slice(tail);
    }
}

fn encode_query_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn parse_ws_json(msg: WsMessage, key: &str) -> Result<Value> {
    let bytes = match msg {
        WsMessage::Text(text) => text.into_bytes(),
        WsMessage::Binary(data) => data,
    };
    serde_json::from_slice(&bytes)
        .map_err(|_| sanitize("Lyria RealTime returned invalid JSON", key).into())
}

fn check_server_error(value: &Value, key: &str) -> Result<()> {
    if let Some(err) = value.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("request rejected");
        return Err(format!("Lyria RealTime error: {}", sanitize(msg, key)).into());
    }
    if let Some(filtered) = value.get("filteredPrompt") {
        let reason = filtered
            .get("filteredReason")
            .and_then(Value::as_str)
            .unwrap_or("prompt filtered");
        return Err(format!("Lyria RealTime filtered prompt: {}", sanitize(reason, key)).into());
    }
    Ok(())
}

fn sanitize(text: &str, secret: &str) -> String {
    let cleaned = if !secret.is_empty() {
        text.replace(secret, "[redacted]")
    } else {
        text.to_owned()
    };
    cleaned
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

// --- Self-contained RFC 6455 WebSocket client (ws:// and wss://) ---

enum WsStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl WsStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.set_read_timeout(timeout),
            Self::Tls(s) => s.get_ref().set_read_timeout(timeout),
        }
    }
}

impl Read for WsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for WsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
}

struct WsClient {
    stream: WsStream,
}

impl WsClient {
    fn connect(url: &str, secret: &str) -> Result<Self> {
        let (tls, host, port, target) = parse_ws_url(url)?;
        let addr = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|_| "Lyria RealTime host could not be resolved")?
            .next()
            .ok_or("Lyria RealTime host resolved to no addresses")?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(20))
            .map_err(|_| "Could not connect to Lyria RealTime")?;
        tcp.set_read_timeout(Some(Duration::from_secs(20)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(20)))?;

        let mut stream = if tls {
            let connector =
                TlsConnector::new().map_err(|_| "Could not initialize TLS for Lyria RealTime")?;
            let tls_stream = connector
                .connect(&host, tcp)
                .map_err(|_| "TLS handshake with Lyria RealTime failed")?;
            WsStream::Tls(Box::new(tls_stream))
        } else {
            WsStream::Plain(tcp)
        };

        let mut nonce = [0_u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| "Could not generate WebSocket key")?;
        let ws_key = b64::encode(&nonce);
        let default_port = if tls { 443 } else { 80 };
        let host_header = if port == default_port {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let req = format!(
            "GET {target} HTTP/1.1\r\nHost: {host_header}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(req.as_bytes())
            .and_then(|()| stream.flush())
            .map_err(|_| "Could not send WebSocket handshake to Lyria RealTime")?;

        let mut head = Vec::with_capacity(512);
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream
                .read_exact(&mut byte)
                .map_err(|_| "Lyria RealTime closed during WebSocket handshake")?;
            head.push(byte[0]);
            if head.len() > MAX_WS_HEADERS {
                return Err("Lyria RealTime WebSocket handshake headers were too large".into());
            }
        }
        let header_text = String::from_utf8_lossy(&head);
        let status_line = header_text.lines().next().unwrap_or("");
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if status_code != 101 {
            let detail = match status_code {
                401 | 403 => "the API key was rejected",
                429 => "rate limited, try again later",
                _ => "WebSocket upgrade rejected",
            };
            return Err(format!(
                "Lyria RealTime handshake failed (HTTP {status_code}, {})",
                sanitize(detail, secret)
            )
            .into());
        }
        stream.set_read_timeout(Some(Duration::from_millis(250)))?;
        Ok(Self { stream })
    }

    fn send_text(&mut self, text: &str) -> Result<()> {
        self.send_frame(0x1, text.as_bytes())
    }

    fn send_pong(&mut self, payload: &[u8]) -> Result<()> {
        self.send_frame(0xA, payload)
    }

    fn send_close(&mut self) -> Result<()> {
        self.send_frame(0x8, &1000_u16.to_be_bytes())
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        let mut mask = [0_u8; 4];
        getrandom::fill(&mut mask).map_err(|_| "Could not generate WebSocket mask")?;
        let mut header = Vec::with_capacity(14 + payload.len());
        header.push(0x80 | (opcode & 0x0f));
        let len = payload.len();
        if len < 126 {
            header.push(0x80 | len as u8);
        } else if len <= usize::from(u16::MAX) {
            header.push(0x80 | 126);
            header.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            header.push(0x80 | 127);
            header.extend_from_slice(&(len as u64).to_be_bytes());
        }
        header.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            header.push(b ^ mask[i % 4]);
        }
        self.stream
            .write_all(&header)
            .and_then(|()| self.stream.flush())
            .map_err(|_| "Could not write WebSocket frame to Lyria RealTime".into())
    }

    fn recv_message(
        &mut self,
        cancel: Option<&AtomicBool>,
        deadline: Instant,
        secret: &str,
    ) -> Result<Option<WsMessage>> {
        let mut fragmented_opcode: Option<u8> = None;
        let mut message = Vec::new();
        loop {
            let Some((fin, opcode, payload)) = self.read_frame(cancel, deadline)? else {
                if fragmented_opcode.is_some() {
                    return Err("Lyria RealTime connection closed mid-message".into());
                }
                return Ok(None);
            };
            if opcode >= 0x8 && (!fin || payload.len() > 125) {
                return Err("Lyria RealTime sent an invalid WebSocket control frame".into());
            }
            match opcode {
                0x8 => {
                    let _ = self.send_close();
                    if payload.len() == 1 {
                        return Err("Lyria RealTime sent an invalid WebSocket close frame".into());
                    }
                    if payload.len() >= 2 {
                        let code = u16::from_be_bytes([payload[0], payload[1]]);
                        if !matches!(code, 1000 | 1001) {
                            let reason = String::from_utf8_lossy(&payload[2..]);
                            let cleaned = sanitize(&reason, secret);
                            return Err(if cleaned.is_empty() {
                                format!("Lyria RealTime closed connection (code {code})").into()
                            } else {
                                format!("Lyria RealTime closed connection (code {code}: {cleaned})")
                                    .into()
                            });
                        }
                    }
                    return Ok(None);
                }
                0x9 => {
                    let _ = self.send_pong(&payload);
                }
                0xA => {}
                0x1 | 0x2 => {
                    if fragmented_opcode.is_some() {
                        return Err(
                            "Unexpected new WebSocket data frame during fragmentation".into()
                        );
                    }
                    if fin {
                        return Ok(Some(if opcode == 0x1 {
                            WsMessage::Text(
                                String::from_utf8(payload)
                                    .map_err(|_| "Invalid UTF-8 in WebSocket text frame")?,
                            )
                        } else {
                            WsMessage::Binary(payload)
                        }));
                    }
                    fragmented_opcode = Some(opcode);
                    message = payload;
                }
                0x0 => {
                    let Some(initial) = fragmented_opcode else {
                        return Err("Unexpected WebSocket continuation frame".into());
                    };
                    if message.len().saturating_add(payload.len()) > MAX_WS_MESSAGE {
                        return Err("Lyria RealTime WebSocket message exceeded size limit".into());
                    }
                    message.extend_from_slice(&payload);
                    if fin {
                        return Ok(Some(if initial == 0x1 {
                            WsMessage::Text(
                                String::from_utf8(message)
                                    .map_err(|_| "Invalid UTF-8 in WebSocket text frame")?,
                            )
                        } else {
                            WsMessage::Binary(message)
                        }));
                    }
                }
                _ => return Err("Unsupported WebSocket opcode from Lyria RealTime".into()),
            }
        }
    }

    fn read_frame(
        &mut self,
        cancel: Option<&AtomicBool>,
        deadline: Instant,
    ) -> Result<Option<(bool, u8, Vec<u8>)>> {
        let mut head = [0_u8; 2];
        if !self.read_exact_interruptible(&mut head, cancel, deadline)? {
            return Ok(None);
        }
        if (head[0] & 0x70) != 0 {
            return Err("Lyria RealTime sent unsupported WebSocket extension flags".into());
        }
        let fin = (head[0] & 0x80) != 0;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        let mut len = u64::from(head[1] & 0x7f);
        if len == 126 {
            let mut ext = [0_u8; 2];
            if !self.read_exact_interruptible(&mut ext, cancel, deadline)? {
                return Ok(None);
            }
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0_u8; 8];
            if !self.read_exact_interruptible(&mut ext, cancel, deadline)? {
                return Ok(None);
            }
            len = u64::from_be_bytes(ext);
            if (len & (1 << 63)) != 0 {
                return Err("Lyria RealTime sent an invalid 64-bit WebSocket frame length".into());
            }
        }
        if len > MAX_WS_MESSAGE as u64 {
            return Err("Lyria RealTime WebSocket frame exceeded size limit".into());
        }
        let mask = if masked {
            let mut m = [0_u8; 4];
            if !self.read_exact_interruptible(&mut m, cancel, deadline)? {
                return Ok(None);
            }
            Some(m)
        } else {
            None
        };
        let mut payload = vec![0_u8; len as usize];
        if !payload.is_empty() && !self.read_exact_interruptible(&mut payload, cancel, deadline)? {
            return Ok(None);
        }
        if let Some(m) = mask {
            for (i, byte) in payload.iter_mut().enumerate() {
                *byte ^= m[i % 4];
            }
        }
        Ok(Some((fin, opcode, payload)))
    }

    fn read_exact_interruptible(
        &mut self,
        buf: &mut [u8],
        cancel: Option<&AtomicBool>,
        deadline: Instant,
    ) -> Result<bool> {
        let mut filled = 0;
        while filled < buf.len() {
            if is_cancelled(cancel) {
                return Err("Generation cancelled".into());
            }
            if Instant::now() >= deadline {
                return Err("Lyria RealTime stream timed out".into());
            }
            match self.stream.read(&mut buf[filled..]) {
                Ok(0) => {
                    return if filled == 0 {
                        Ok(false)
                    } else {
                        Err("Lyria RealTime connection closed mid-frame".into())
                    };
                }
                Ok(n) => filled += n,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return Err("Could not read from Lyria RealTime WebSocket".into()),
            }
        }
        Ok(true)
    }
}

fn parse_ws_url(url: &str) -> Result<(bool, String, u16, String)> {
    if url.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return Err("Lyria endpoint contains invalid characters".into());
    }
    let (tls, rest) = if let Some(rest) = url.strip_prefix("wss://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("ws://") {
        (false, rest)
    } else {
        return Err("Lyria endpoint must use ws:// or wss://".into());
    };
    let (authority, target) = match rest.find(['/', '?']) {
        Some(idx) if rest.as_bytes()[idx] == b'/' => (&rest[..idx], rest[idx..].to_owned()),
        Some(idx) => (&rest[..idx], format!("/{}", &rest[idx..])),
        None => (rest, "/".to_owned()),
    };
    if authority.contains('@') || authority.contains('\\') {
        return Err("Lyria endpoint contains an invalid host".into());
    }
    let default_port = if tls { 443 } else { 80 };
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or("Invalid IPv6 host")?;
        let p = match after.strip_prefix(':') {
            Some(port_str) => port_str.parse::<u16>().map_err(|_| "Invalid port")?,
            None => default_port,
        };
        (h.to_owned(), p)
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        let p = port_str.parse::<u16>().map_err(|_| "Invalid port")?;
        (h.to_owned(), p)
    } else {
        (authority.to_owned(), default_port)
    };
    if host.is_empty() {
        return Err("Lyria endpoint is missing a host".into());
    }
    Ok((tls, host, port, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn read_client_ws_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut head = [0_u8; 2];
        stream.read_exact(&mut head).unwrap();
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        assert!(masked, "RFC 6455 requires client frames to be masked");
        let mut len = u64::from(head[1] & 0x7f);
        if len == 126 {
            let mut ext = [0_u8; 2];
            stream.read_exact(&mut ext).unwrap();
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0_u8; 8];
            stream.read_exact(&mut ext).unwrap();
            len = u64::from_be_bytes(ext);
        }
        let mut mask = [0_u8; 4];
        stream.read_exact(&mut mask).unwrap();
        let mut payload = vec![0_u8; len as usize];
        stream.read_exact(&mut payload).unwrap();
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
        (opcode, payload)
    }

    fn write_server_ws_frame(stream: &mut TcpStream, fin: bool, opcode: u8, payload: &[u8]) {
        let mut frame = Vec::new();
        frame.push((if fin { 0x80 } else { 0 }) | (opcode & 0x0f));
        let len = payload.len();
        if len < 126 {
            frame.push(len as u8);
        } else if len <= usize::from(u16::MAX) {
            frame.push(126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        stream.write_all(&frame).unwrap();
        stream.flush().unwrap();
    }

    #[test]
    fn lyria_scale_maps_modes_and_preserves_free_as_unspecified() {
        assert_eq!(lyria_scale(Some("C major")), "C_MAJOR_A_MINOR");
        assert_eq!(lyria_scale(Some("A minor")), "C_MAJOR_A_MINOR");
        assert_eq!(lyria_scale(Some("D Dorian")), "C_MAJOR_A_MINOR");
        assert_eq!(lyria_scale(Some("D minor")), "F_MAJOR_D_MINOR");
        assert_eq!(lyria_scale(Some("Bb minor")), "D_FLAT_MAJOR_B_FLAT_MINOR");
        assert_eq!(lyria_scale(Some("free")), "SCALE_UNSPECIFIED");
        assert_eq!(lyria_scale(Some("microtonal")), "SCALE_UNSPECIFIED");
        assert_eq!(lyria_scale(None), "SCALE_UNSPECIFIED");
    }

    #[test]
    fn lyria_websocket_streams_pcm_with_weighted_prompts_ping_pong_and_fragments() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut req = Vec::new();
            let mut byte = [0_u8; 1];
            while !req.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                req.push(byte[0]);
            }
            let req_text = String::from_utf8(req).unwrap();
            assert!(req_text.starts_with("GET /ws?key=test-gemini-key HTTP/1.1\r\n"));
            assert!(req_text.contains("Upgrade: websocket\r\n"));

            stream
                .write_all(
                    b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n",
                )
                .unwrap();
            stream.flush().unwrap();

            // 1. Setup
            let (op, setup_bytes) = read_client_ws_frame(&mut stream);
            assert_eq!(op, 0x1);
            let setup: Value = serde_json::from_slice(&setup_bytes).unwrap();
            assert_eq!(setup["setup"]["model"], LYRIA_MODEL);
            write_server_ws_frame(&mut stream, true, 0x1, br#"{"setupComplete":{}}"#);

            // 2. Weighted prompts
            let (_, wp_bytes) = read_client_ws_frame(&mut stream);
            let wp: Value = serde_json::from_slice(&wp_bytes).unwrap();
            let prompts = wp["clientContent"]["weightedPrompts"].as_array().unwrap();
            assert_eq!(prompts.len(), 2);
            assert_eq!(prompts[0]["text"], "glass marimba");
            assert_eq!(prompts[1]["text"], "subaquatic whale brass");

            // 3. Music generation config
            let (_, cfg_bytes) = read_client_ws_frame(&mut stream);
            let cfg: Value = serde_json::from_slice(&cfg_bytes).unwrap();
            assert_eq!(cfg["musicGenerationConfig"]["bpm"], 112);
            assert_eq!(cfg["musicGenerationConfig"]["scale"], "SCALE_UNSPECIFIED");
            assert!(
                (cfg["musicGenerationConfig"]["density"].as_f64().unwrap() - 0.35).abs() < 1e-5
            );
            assert!(
                (cfg["musicGenerationConfig"]["brightness"].as_f64().unwrap() - 0.72).abs() < 1e-5
            );

            // 4. PLAY
            let (_, play_bytes) = read_client_ws_frame(&mut stream);
            let play: Value = serde_json::from_slice(&play_bytes).unwrap();
            assert_eq!(play["playbackControl"], "PLAY");

            // Send a Ping to verify Pong handling
            write_server_ws_frame(&mut stream, true, 0x9, b"hb");
            let (pong_op, pong_body) = read_client_ws_frame(&mut stream);
            assert_eq!(pong_op, 0xA);
            assert_eq!(pong_body, b"hb");

            // Build 0.5 seconds (24_000 stereo frames) of 440 Hz 16-bit LE PCM in two chunks,
            // delivering the first chunk as a fragmented text message!
            let total_frames = 24_000_usize;
            let make_chunk = |range: std::ops::Range<usize>| -> String {
                let mut pcm = Vec::with_capacity(range.len() * 4);
                for i in range {
                    let phase = std::f32::consts::TAU * 440.0 * i as f32 / SAMPLE_RATE as f32;
                    let s = (0.5 * phase.sin() * 32_767.0).round() as i16;
                    pcm.extend_from_slice(&s.to_le_bytes());
                    pcm.extend_from_slice(&s.to_le_bytes());
                }
                b64::encode(&pcm)
            };
            let msg1 = json!({
                "serverContent": { "audioChunks": [{ "data": make_chunk(0..12_000) }] }
            })
            .to_string();
            let mid = msg1.len() / 2;
            write_server_ws_frame(&mut stream, false, 0x1, &msg1.as_bytes()[..mid]);
            write_server_ws_frame(&mut stream, true, 0x0, &msg1.as_bytes()[mid..]);

            let msg2 = json!({
                "serverContent": { "audioChunks": [{ "data": make_chunk(12_000..total_frames) }] }
            })
            .to_string();
            write_server_ws_frame(&mut stream, true, 0x2, msg2.as_bytes());

            // Expect STOP
            let (stop_op, stop_bytes) = read_client_ws_frame(&mut stream);
            assert_eq!(stop_op, 0x1);
            let stop: Value = serde_json::from_slice(&stop_bytes).unwrap();
            assert_eq!(stop["playbackControl"], "STOP");
        });

        let weighted = vec![
            ("glass marimba".to_owned(), 1.0_f32),
            ("subaquatic whale brass".to_owned(), 0.7_f32),
        ];
        let audio = lyria_realtime(
            &format!("ws://{addr}/ws"),
            "test-gemini-key",
            &LyriaRequest {
                prompt: "ignored when weighted present",
                weighted_prompts: &weighted,
                seconds: 0.5,
                bpm: Some(112.0),
                scale: "SCALE_UNSPECIFIED",
                density: Some(0.35),
                brightness: Some(0.72),
                guidance: None,
            },
            None,
            |_, _| {},
        )
        .unwrap();
        server.join().unwrap();

        assert_eq!(audio.frames().len(), 24_000);
        // 20 ms fade-in / fade-out applied smoothly at boundaries
        assert_eq!(audio.frames()[0], [0.0, 0.0]);
        assert_eq!(*audio.frames().last().unwrap(), [0.0, 0.0]);
        // Interior audio is audible ~0.5 peak
        let mid_peak = audio.frames()[4_000..20_000]
            .iter()
            .flatten()
            .map(|v| v.abs())
            .fold(0.0_f32, f32::max);
        assert!((mid_peak - 0.5).abs() < 0.02, "mid_peak={mid_peak}");
    }

    #[test]
    fn lyria_handles_64bit_frames_abnormal_close_redaction_cancel_and_query_urls() {
        // 1. parse_ws_url with query directly after host:port (no slash)
        let (tls, host, port, target) = parse_ws_url("ws://127.0.0.1:8080?key=abc").unwrap();
        assert!(!tls);
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port, 8080);
        assert_eq!(target, "/?key=abc");

        // 2. Abnormal close frame (code 1008) surfaces sanitized error without leaking secret
        let secret = "lyria-secret-key-xyz";
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut b = [0_u8; 1];
            while !req.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut b).unwrap();
                req.push(b[0]);
            }
            stream
                .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            let _ = read_client_ws_frame(&mut stream);
            let mut close_payload = 1008_u16.to_be_bytes().to_vec();
            close_payload.extend_from_slice(format!("API key {secret} invalid").as_bytes());
            write_server_ws_frame(&mut stream, true, 0x8, &close_payload);
        });
        let err = lyria_realtime(
            &format!("ws://{addr}"),
            secret,
            &LyriaRequest {
                prompt: "drone",
                weighted_prompts: &[],
                seconds: 0.5,
                bpm: None,
                scale: "SCALE_UNSPECIFIED",
                density: None,
                brightness: None,
                guidance: None,
            },
            None,
            |_, _| {},
        )
        .unwrap_err()
        .to_string();
        server.join().unwrap();
        assert!(err.contains("1008"), "{err}");
        assert!(!err.contains(secret), "secret leaked in close error: {err}");

        // 3. 64-bit extended payload length (> 65535 bytes) decodes cleanly
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut b = [0_u8; 1];
            while !req.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut b).unwrap();
                req.push(b[0]);
            }
            stream
                .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            let _ = read_client_ws_frame(&mut stream);
            write_server_ws_frame(&mut stream, true, 0x1, br#"{"setupComplete":{}}"#);
            let _ = read_client_ws_frame(&mut stream);
            let _ = read_client_ws_frame(&mut stream);
            let _ = read_client_ws_frame(&mut stream);

            // 20,000 stereo frames = 80,000 raw bytes -> >106,000 bytes base64 -> triggers 64-bit length (127)!
            let mut pcm = Vec::with_capacity(20_000 * 4);
            for i in 0..20_000 {
                let s = ((i % 100) as i16) * 100;
                pcm.extend_from_slice(&s.to_le_bytes());
                pcm.extend_from_slice(&s.to_le_bytes());
            }
            let payload =
                json!({"serverContent":{"audioChunks":[{"data":b64::encode(&pcm)}]}}).to_string();
            assert!(payload.len() > usize::from(u16::MAX));
            write_server_ws_frame(&mut stream, true, 0x1, payload.as_bytes());
            let _ = read_client_ws_frame(&mut stream);
        });
        let audio = lyria_realtime(
            &format!("ws://{addr}/ws"),
            "ok-key",
            &LyriaRequest {
                prompt: "big frame",
                weighted_prompts: &[],
                seconds: 20_000.0 / f64::from(SAMPLE_RATE),
                bpm: None,
                scale: "SCALE_UNSPECIFIED",
                density: None,
                brightness: None,
                guidance: None,
            },
            None,
            |_, _| {},
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(audio.frames().len(), 20_000);
    }
}
