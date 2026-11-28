use super::*;
use crate::b64;
use crate::keys::key_from_sources;
use crate::test_http::{Reply, part, serve, serve_handler, started};
use serde_json::json;
use std::env::{self, VarError};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "pretend-key-never-print";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let mut serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        loop {
            let path =
                env::temp_dir().join(format!("nada-gen-test-{}-{serial}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    serial = COUNTER.fetch_add(1, Ordering::Relaxed);
                }
                Err(err) => panic!("Creating test directory failed ({err})"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sine_audio(hz: f64, seconds: f64) -> Audio {
    let len = (seconds * f64::from(SAMPLE_RATE)).round() as usize;
    Audio::from_stereo(
        (0..len)
            .map(|i| {
                let s = 0.45
                    * (std::f64::consts::TAU * hz * i as f64 / f64::from(SAMPLE_RATE)).sin() as f32;
                [s, s]
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn auto_picks_capability_and_available_key() {
    let mut request =
        GenerationRequest::new("riff".into(), "sitar".into(), Shape::Text, ".".into());
    let both = |_| Ok(Some(KEY.into()));
    let eleven = |provider| Ok((provider == Provider::ElevenLabs).then(|| KEY.into()));
    let fal_only = |provider| Ok((provider == Provider::Fal).then(|| KEY.into()));
    let lyria_only = |provider| Ok((provider == Provider::Lyria).then(|| KEY.into()));

    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::Stability
    );
    assert_eq!(
        select_provider(&request, eleven).unwrap().0,
        Provider::ElevenLabs
    );
    assert_eq!(
        select_provider(&request, fal_only).unwrap().0,
        Provider::Fal
    );
    assert_eq!(
        select_provider(&request, lyria_only).unwrap().0,
        Provider::Lyria
    );
    request.options.loop_audio = true;
    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::ElevenLabs
    );
    request.options.loop_audio = false;
    request.options.seconds = Some(0.5);
    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::ElevenLabs
    );
    request.options.seconds = Some(60.0);
    let error = select_provider(&request, eleven).unwrap_err().to_string();
    assert!(error.contains("STABILITY_API_KEY"));
    assert!(error.contains("keys.toml"));
    assert!(error.contains("platform.stability.ai/account/keys"));
    assert!(!error.contains(KEY));

    request.options.density = Some(0.4);
    assert_eq!(select_provider(&request, both).unwrap().0, Provider::Lyria);
    request.options.density = None;

    request.options.fal_model = Some("fal-ai/stable-audio-25".into());
    assert_eq!(select_provider(&request, both).unwrap().0, Provider::Fal);
    request.options.fal_model = None;

    request.shape = Shape::Sketch {
        voice: "hum.wav".into(),
    };
    request.options.seconds = Some(0.5);
    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::Stability
    );
    assert_eq!(
        select_provider(&request, fal_only).unwrap().0,
        Provider::Fal
    );
    request.provider = Provider::ElevenLabs;
    assert!(select_provider(&request, both).is_err());
    request.provider = Provider::Lyria;
    assert!(select_provider(&request, both).is_err());
}

#[test]
fn provider_from_str_accepts_all_aliases() {
    assert_eq!("fal".parse::<Provider>().unwrap(), Provider::Fal);
    assert_eq!("fal.ai".parse::<Provider>().unwrap(), Provider::Fal);
    assert_eq!("lyria".parse::<Provider>().unwrap(), Provider::Lyria);
    assert_eq!("google".parse::<Provider>().unwrap(), Provider::Lyria);
    assert_eq!(
        "lyria-realtime".parse::<Provider>().unwrap(),
        Provider::Lyria
    );
}

#[test]
fn env_keys_take_precedence_and_parse_errors_keep_them_private() {
    let scratch = Scratch::new();
    let path = scratch.0.join("keys.toml");
    fs::write(&path, format!("STABILITY_API_KEY = \"{KEY}\"")).unwrap();
    let lookup = |value| key_from_sources("STABILITY_API_KEY", value, Some(&path));
    assert_eq!(
        lookup(Ok("my-env-key".into())).unwrap().as_deref(),
        Some("my-env-key")
    );
    assert_eq!(
        lookup(Err(VarError::NotPresent)).unwrap().as_deref(),
        Some(KEY)
    );
    fs::write(&path, format!("STABILITY_API_KEY = \"{KEY}")).unwrap();
    let error = lookup(Err(VarError::NotPresent)).unwrap_err();
    assert!(error.to_string().contains("Invalid TOML"));
    assert!(!format!("{error} {error:?}").contains(KEY));
    assert!(lookup(Ok("broken\r\nkey".into())).is_err());
}

#[test]
fn blends_aligned_level_matched_sources_with_the_longer_tail() {
    let a = Audio::from_stereo([[0.0, 0.0], [0.5, 0.0], [-0.5, 0.0]].to_vec()).unwrap();
    let b = Audio::from_stereo([[0.0, 0.1], [0.0, -0.1], [0.0, 0.1]].to_vec()).unwrap();
    let mixed = blend(&a, &b).unwrap();
    let expected = [[0.25, 0.25], [-0.25, -0.25], [0.0, 0.25]];
    assert_eq!(mixed.frames(), &expected);
}

#[test]
fn blend_ratio_weights_source_a_vs_source_b() {
    let a = Audio::from_stereo(vec![[0.4, 0.0], [-0.4, 0.0]]).unwrap();
    let b = Audio::from_stereo(vec![[0.0, 0.4], [0.0, -0.4]]).unwrap();

    let all_a = blend_with_ratio(&a, &b, 0.0).unwrap();
    assert!((all_a.frames()[0][0] - 0.4).abs() < 1e-5);
    assert!(all_a.frames()[0][1].abs() < 1e-5);

    let all_b = blend_with_ratio(&a, &b, 1.0).unwrap();
    assert!(all_b.frames()[0][0].abs() < 1e-5);
    assert!((all_b.frames()[0][1] - 0.4).abs() < 1e-5);

    let quarter_b = blend_with_ratio(&a, &b, 0.25).unwrap();
    assert!((quarter_b.frames()[0][0] - 0.3).abs() < 1e-5);
    assert!((quarter_b.frames()[0][1] - 0.1).abs() < 1e-5);
}

#[test]
fn short_sketch_is_padded_for_the_api_and_cropped_in_the_saved_wav() {
    let scratch = Scratch::new();
    let source_path = scratch.0.join("sketch.wav");
    let source = Audio::from_stereo(vec![[0.25, -0.25]; 24_000]).unwrap();
    source.save_wav(&source_path).unwrap();
    let model_audio = Audio::from_stereo(vec![[0.2, -0.2]; 6 * SAMPLE_RATE as usize]).unwrap();
    let (base, server) = serve(vec![
        started(),
        Reply::new(200, model_audio.to_wav().unwrap()).header("seed", "13"),
    ]);
    let mut request = GenerationRequest::new(
        "reed / sketch".into(),
        "A bass clarinet".into(),
        Shape::Sketch {
            voice: source_path.clone(),
        },
        scratch.0.join("prints"),
    );
    request.options.seed = Some(10);
    let result = generate_at(
        &request,
        &format!("{base}/v2beta"),
        "",
        Duration::ZERO,
        |_| Ok(Some(KEY.into())),
    )
    .unwrap();
    let sound = &result[0];
    assert_eq!(sound.path.file_name().unwrap(), "reed-sketch.wav");
    assert_eq!(sound.provenance.model, STABILITY_MODEL);
    assert_eq!(sound.provenance.seed, Some(13));
    assert_eq!(sound.provenance.prompt, "A bass clarinet");
    assert_eq!(sound.provenance.strength, Some(0.35));
    assert_eq!(sound.provenance.source_sounds, vec![source_path]);
    assert!(sound.provenance.generated_at_utc.ends_with('Z'));
    let saved = Audio::read(&sound.path).unwrap();
    assert!((saved.seconds() - 0.5).abs() < 0.001);
    assert_eq!(saved.frames().last(), Some(&[0.0, 0.0]));
    let requests = server.join().unwrap();
    let post = &requests[0];
    assert_eq!(
        post.line,
        "POST /v2beta/audio/stable-audio/audio-to-audio HTTP/1.1"
    );
    assert_eq!(part(post, "strength"), Some(b"0.35".as_slice()));
    assert_eq!(part(post, "duration"), Some(b"6".as_slice()));
    assert_eq!(part(post, "seed"), Some(b"10".as_slice()));
    assert!(
        String::from_utf8_lossy(&post.body)
            .contains("filename=\"source.wav\"\r\nContent-Type: audio/wav")
    );
    let posted = Audio::decode(part(post, "audio").unwrap()).unwrap();
    assert_eq!(posted.seconds(), 6.0);
    assert_eq!(&posted.frames()[..24_000], source.frames());
    assert!(
        posted.frames()[24_000..]
            .iter()
            .all(|&frame| frame == [0.0; 2])
    );
}

#[test]
fn strength_override_applies_to_sketch_and_source_variations() {
    let scratch = Scratch::new();
    let source_path = scratch.0.join("voice.wav");
    Audio::from_stereo(vec![[0.2, -0.2]; 48_000])
        .unwrap()
        .save_wav(&source_path)
        .unwrap();
    let opts = GenerationOptions {
        strength: Some(0.68),
        ..Default::default()
    };

    let (_, _, sketch_strength) = prepare_source(
        &Shape::Sketch {
            voice: source_path.clone(),
        },
        &opts,
    )
    .unwrap();
    assert_eq!(sketch_strength, Some(0.68));

    let (_, _, var_strength) = prepare_source(
        &Shape::Variations {
            source: Some(source_path),
            count: NonZeroU8::new(2).unwrap(),
        },
        &opts,
    )
    .unwrap();
    assert_eq!(var_strength, Some(0.68));
}

#[test]
fn variations_wrap_distinct_seeds_and_save_without_overwriting() {
    let scratch = Scratch::new();
    let audio = Audio::from_stereo(vec![[0.1, -0.1]; 4_800])
        .unwrap()
        .to_wav()
        .unwrap();
    let mut job_seeds = std::collections::HashMap::<String, String>::new();
    let mut counter = 0_u32;
    let (url, server) = serve_handler(4, move |req, _| {
        if req.line.starts_with("POST ") {
            counter += 1;
            let seed = String::from_utf8_lossy(part(req, "seed").unwrap()).into_owned();
            let id = format!("{:064x}", counter);
            job_seeds.insert(id.clone(), seed);
            Reply::new(202, format!(r#"{{"id":"{id}"}}"#))
        } else {
            let id = req
                .line
                .split_whitespace()
                .nth(1)
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap();
            let seed = job_seeds.get(id).cloned().unwrap_or_default();
            Reply::new(200, audio.clone()).header("seed", seed)
        }
    });
    let mut request = GenerationRequest::new(
        "take".into(),
        "a steel pluck".into(),
        Shape::Variations {
            source: None,
            count: NonZeroU8::new(2).unwrap(),
        },
        scratch.0.clone(),
    );
    request.options.seed = Some(MAX_SEED);
    let existing = scratch.0.join("take-1.wav");
    fs::write(&existing, b"existing").unwrap();
    let results =
        generate_at(&request, &url, "", Duration::ZERO, |_| Ok(Some(KEY.into()))).unwrap();
    assert_eq!(results[0].provenance.seed, Some(MAX_SEED));
    assert_eq!(results[1].provenance.seed, Some(1));
    assert_eq!(fs::read(existing).unwrap(), b"existing");
    assert_eq!(results[0].path.file_name().unwrap(), "take-1-2.wav");
    assert_eq!(results[1].path.file_name().unwrap(), "take-2.wav");
    let requests = server.join().unwrap();
    let mut posted_seeds: Vec<String> = requests
        .iter()
        .filter(|r| r.line.starts_with("POST "))
        .map(|r| String::from_utf8_lossy(part(r, "seed").unwrap()).into_owned())
        .collect();
    posted_seeds.sort();
    assert_eq!(posted_seeds, vec!["1".to_owned(), MAX_SEED.to_string()]);
}

#[test]
fn parallel_variations_preserve_succeeded_takes_on_partial_failure() {
    let scratch = Scratch::new();
    let audio = Audio::from_stereo(vec![[0.1, -0.1]; 4_800])
        .unwrap()
        .to_wav()
        .unwrap();
    // 3 variations: seed 100 & 101 succeed, seed 102 fails with 400 (non-transient).
    let (url, server) = serve_handler(5, move |req, _| {
        if req.line.starts_with("POST ") {
            let seed = String::from_utf8_lossy(part(req, "seed").unwrap()).into_owned();
            if seed == "102" {
                Reply::new(400, r#"{"message":"bad variation"}"#)
            } else {
                let id = format!("{:064x}", seed.parse::<u64>().unwrap());
                Reply::new(202, format!(r#"{{"id":"{id}"}}"#))
            }
        } else {
            Reply::new(200, audio.clone())
        }
    });
    let mut request = GenerationRequest::new(
        "take".into(),
        "a steel pluck".into(),
        Shape::Variations {
            source: None,
            count: NonZeroU8::new(3).unwrap(),
        },
        scratch.0.clone(),
    );
    request.options.seed = Some(100);
    let outcome = generate_with_endpoints(
        &request,
        ProviderEndpoints {
            stability: &url,
            ..ProviderEndpoints::default()
        },
        Duration::ZERO,
        None,
        |_| Ok(Some(KEY.into())),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.sounds.len(), 2);
    assert_eq!(outcome.failed_takes.len(), 1);
    assert_eq!(outcome.failed_takes[0].index, 2);
    assert!(!outcome.warnings.is_empty());
    // Both succeeded WAV files must still exist on disk!
    for sound in &outcome.sounds {
        assert!(sound.path.is_file(), "paid take was unexpectedly deleted");
    }
    server.join().unwrap();
}

#[test]
fn variations_return_error_only_when_all_takes_fail() {
    let scratch = Scratch::new();
    let (url, server) = serve_handler(2, |_, _| Reply::new(400, r#"{"message":"all failed"}"#));
    let request = GenerationRequest::new(
        "take".into(),
        "a steel pluck".into(),
        Shape::Variations {
            source: None,
            count: NonZeroU8::new(2).unwrap(),
        },
        scratch.0.clone(),
    );
    assert!(
        generate_with_endpoints(
            &request,
            ProviderEndpoints {
                stability: &url,
                ..ProviderEndpoints::default()
            },
            Duration::ZERO,
            None,
            |_| Ok(Some(KEY.into())),
            |_| {},
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    server.join().unwrap();
}

#[test]
fn single_pass_scale_fitting_and_experimental_pitch_preservation() {
    let scratch = Scratch::new();
    // 277.18 Hz = C#4 (MIDI 61) + 20 cents (~280.4 Hz).
    // In D Dorian (D E F G A B C), closest in-scale note is D4 (MIDI 62, 293.665 Hz),
    // which is +0.80 semitones (+80 cents) in ONE single stretch_and_shift pass!
    let c_sharp_plus_20c = 440.0 * 2.0_f64.powf((61.20 - 69.0) / 12.0);
    let wav = sine_audio(c_sharp_plus_20c, 1.5).to_wav().unwrap();

    // 1) With fit_key = true and target_scale = "D Dorian": snaps to D4 in one pass.
    let (url1, s1) = serve(vec![started(), Reply::new(200, wav.clone())]);
    let mut req = GenerationRequest::new(
        "fitted".into(),
        "glass drone".into(),
        Shape::Text,
        scratch.0.clone(),
    );
    req.fit_key = true;
    req.target_scale = Some("D Dorian".into());
    let fitted = generate_at(&req, &url1, "", Duration::ZERO, |_| Ok(Some(KEY.into()))).unwrap();
    s1.join().unwrap();
    let root = fitted[0].analysis.root_note.unwrap();
    assert_eq!(root.midi, 62, "expected D4 (MIDI 62), got {}", root.midi);
    assert!(
        (fitted[0].processing.pitch_shift_cents - 80.0).abs() < 5.0,
        "expected ~+80 cents single shift, got {}",
        fitted[0].processing.pitch_shift_cents
    );
    assert!((root.hz - 293.665).abs() < 2.0, "got {} Hz", root.hz);

    // 2) With fit_key = false (default!): natural microtonal pitch is preserved untouched!
    let (url2, s2) = serve(vec![started(), Reply::new(200, wav.clone())]);
    let req_free = GenerationRequest::new(
        "microtonal".into(),
        "glass drone".into(),
        Shape::Text,
        scratch.0.clone(),
    );
    let free = generate_at(&req_free, &url2, "", Duration::ZERO, |_| {
        Ok(Some(KEY.into()))
    })
    .unwrap();
    s2.join().unwrap();
    assert_eq!(free[0].processing.pitch_shift_cents, 0.0);
    assert!(
        (free[0].analysis.root_note.unwrap().hz - c_sharp_plus_20c).abs() < 1.5,
        "natural microtonal pitch must remain intact"
    );

    // 3) Intentional experimental fractional pitch warp (+3.37 semitones) without scale snap!
    let (url3, s3) = serve(vec![started(), Reply::new(200, wav)]);
    let mut req_warp = GenerationRequest::new(
        "warped".into(),
        "glass drone".into(),
        Shape::Text,
        scratch.0.clone(),
    );
    req_warp.options.pitch_shift_semitones = Some(3.37);
    let warped = generate_at(&req_warp, &url3, "", Duration::ZERO, |_| {
        Ok(Some(KEY.into()))
    })
    .unwrap();
    s3.join().unwrap();
    let expected_hz = c_sharp_plus_20c * 2.0_f64.powf(3.37 / 12.0);
    assert!((warped[0].processing.pitch_shift_cents - 337.0).abs() < 0.5);
    assert!(
        (warped[0].analysis.root_note.unwrap().hz - expected_hz).abs() < 3.0,
        "expected ~{expected_hz:.1} Hz, got {} Hz",
        warped[0].analysis.root_note.unwrap().hz
    );
}

#[test]
fn short_loop_warns_and_keeps_take_instead_of_discarding_credits() {
    let scratch = Scratch::new();
    // 0.8 s audio, while 1 bar at 120 BPM (4 beats) is 2.0 s -> shorter than 1 bar!
    let wav = sine_audio(220.0, 0.8).to_wav().unwrap();
    let (url, server) = serve(vec![started(), Reply::new(200, wav)]);
    let mut req = GenerationRequest::new(
        "short_loop".into(),
        "percussive hit".into(),
        Shape::Text,
        scratch.0.clone(),
    );
    req.options.loop_audio = true;
    req.hints.bpm = Some(120.0);
    req.beats_per_bar = Some(4.0);
    let outcome = generate_with_endpoints(
        &req,
        ProviderEndpoints {
            stability: &url,
            ..ProviderEndpoints::default()
        },
        Duration::ZERO,
        None,
        |_| Ok(Some(KEY.into())),
        |_| {},
    )
    .unwrap();
    server.join().unwrap();
    assert_eq!(outcome.sounds.len(), 1);
    assert!(outcome.sounds[0].path.is_file());
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| w.contains("shorter than one project bar"))
    );
}

#[test]
fn generate_with_endpoints_end_to_end_lyria_websocket_to_wav_and_progress() {
    let scratch = Scratch::new();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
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

        let read_ws = |s: &mut std::net::TcpStream| -> Vec<u8> {
            let mut h = [0_u8; 2];
            s.read_exact(&mut h).unwrap();
            let mut len = u64::from(h[1] & 0x7f);
            if len == 126 {
                let mut e = [0_u8; 2];
                s.read_exact(&mut e).unwrap();
                len = u64::from(u16::from_be_bytes(e));
            }
            let mut mask = [0_u8; 4];
            s.read_exact(&mut mask).unwrap();
            let mut data = vec![0_u8; len as usize];
            s.read_exact(&mut data).unwrap();
            for (i, byte) in data.iter_mut().enumerate() {
                *byte ^= mask[i % 4];
            }
            data
        };
        let send_ws = |s: &mut std::net::TcpStream, text: &str| {
            let bytes = text.as_bytes();
            let mut frame = vec![0x81_u8];
            if bytes.len() < 126 {
                frame.push(bytes.len() as u8);
            } else if bytes.len() <= usize::from(u16::MAX) {
                frame.push(126);
                frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
            } else {
                frame.push(127);
                frame.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
            }
            frame.extend_from_slice(bytes);
            s.write_all(&frame).unwrap();
            s.flush().unwrap();
        };

        let _setup = read_ws(&mut stream);
        send_ws(&mut stream, r#"{"setupComplete":{}}"#);
        let _prompts = read_ws(&mut stream);
        let _config = read_ws(&mut stream);
        let _play = read_ws(&mut stream);

        // Send 0.5 s of 330 Hz stereo 16-bit PCM
        let mut pcm = Vec::with_capacity(24_000 * 4);
        for i in 0..24_000 {
            let sample =
                (0.4 * (std::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin() * 32_767.0)
                    .round() as i16;
            pcm.extend_from_slice(&sample.to_le_bytes());
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        send_ws(
            &mut stream,
            &json!({"serverContent": {"audioChunks": [{"data": b64::encode(&pcm)}]}}).to_string(),
        );
        let _stop = read_ws(&mut stream);
    });

    let mut request = GenerationRequest::new(
        "whale_glass".into(),
        "glass marimba".into(),
        Shape::Text,
        scratch.0.clone(),
    );
    request.provider = Provider::Lyria;
    request.options.seconds = Some(0.5);
    request.options.density = Some(0.4);
    request.options.brightness = Some(0.8);
    request.options.weighted_prompts =
        vec![("glass marimba".into(), 1.0), ("whale brass".into(), 0.7)];

    let progress_events = Mutex::new(Vec::new());
    let outcome = generate_with_endpoints(
        &request,
        ProviderEndpoints {
            lyria: &format!("ws://{addr}/lyria"),
            ..ProviderEndpoints::default()
        },
        Duration::ZERO,
        None,
        |_| Ok(Some(KEY.into())),
        |evt| progress_events.lock().unwrap().push(evt),
    )
    .unwrap();
    server.join().unwrap();

    assert_eq!(outcome.sounds.len(), 1);
    let sound = &outcome.sounds[0];
    assert_eq!(sound.provenance.provider, Provider::Lyria);
    assert_eq!(sound.provenance.model, LYRIA_MODEL);
    assert_eq!(sound.provenance.density, Some(0.4));
    assert_eq!(sound.provenance.brightness, Some(0.8));
    assert!(sound.path.is_file());
    let loaded = Audio::read(&sound.path).unwrap();
    assert!((loaded.seconds() - 0.5).abs() < 0.05);
    assert!(!progress_events.into_inner().unwrap().is_empty());
}

#[test]
fn a_model_can_fill_a_generation_request_from_json() {
    let request: GenerationRequest = serde_json::from_str(
        r#"{
        "name": "wood rim",
        "prompt": "A pitched woodblock",
        "shape": {"kind":"text"},
        "output_dir": "sounds",
        "options": {"seconds": 0.75},
        "hints": {"key":"Bb minor"}
    }"#,
    )
    .unwrap();
    assert!(matches!(request.shape, Shape::Text));
    assert_eq!(request.provider, Provider::Auto);
    assert_eq!(request.options.seconds, Some(0.75));
    assert!(!request.options.eleven_wav);
    assert!(!request.fit_key);
    assert_eq!(request.hints.key, Some("A# minor".parse().unwrap()));
    assert_eq!(
        serde_json::to_value(request).unwrap()["shape"]["kind"],
        "text"
    );
}

#[test]
fn processing_reports_a_short_provider_take_separately_from_trim_and_peak_reduction() {
    let audio = Audio::from_stereo(
        (0..48_000)
            .map(|i| if i < 4_800 { [0.0; 2] } else { [1.1, -0.55] })
            .collect(),
    )
    .unwrap();
    let (processed, report) = process_result(&audio.to_wav().unwrap(), None).unwrap();
    assert_eq!(report.received_seconds, 1.0);
    assert_eq!(report.cropped_seconds, 0.0);
    assert!((report.trimmed_seconds - 0.097).abs() < 0.001);
    assert_eq!(peak(processed.frames()), 0.98);
    assert!(report.gain_db < 0.0);
}

#[test]
fn fal_audio_to_audio_and_elevenlabs_free_tempo_loop_work_end_to_end() {
    let scratch = Scratch::new();
    let source_path = scratch.0.join("src.wav");
    let src_audio = sine_audio(220.0, 1.0);
    src_audio.save_wav(&source_path).unwrap();

    // 1. fal.ai audio-to-audio routes to FAL_AUDIO_TO_AUDIO_MODEL with data:audio/wav;base64 URI
    let out_wav = sine_audio(220.0, 6.0).to_wav().unwrap();
    let (cdn_url, cdn_server) = serve(vec![Reply::new(200, out_wav)]);
    let cdn_audio_url = format!("{cdn_url}/a2a.wav");
    let (fal_url, fal_server) = serve_handler(3, move |req, base| {
        if req.line == format!("POST /{FAL_AUDIO_TO_AUDIO_MODEL} HTTP/1.1") {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert!(
                body["audio_url"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:audio/wav;base64,")
            );
            assert!((body["strength"].as_f64().unwrap() - 0.42).abs() < 1e-5);
            Reply::new(
                200,
                json!({
                    "request_id": "a2a-1",
                    "status_url": format!("{base}/a2a-1/status"),
                    "response_url": format!("{base}/a2a-1")
                })
                .to_string(),
            )
        } else if req.line == "GET /a2a-1/status HTTP/1.1" {
            Reply::new(200, r#"{"status":"COMPLETED"}"#)
        } else {
            Reply::new(
                200,
                json!({"audio_file": {"url": cdn_audio_url}, "seed": 77}).to_string(),
            )
        }
    });

    let staging = scratch.0.join("staging");
    let mut req = GenerationRequest::new(
        "morphed".into(),
        "glass texture".into(),
        Shape::Transform {
            source: source_path,
            strength: 0.42,
        },
        staging.clone(),
    );
    req.provider = Provider::Fal;
    let outcome = generate_with_endpoints(
        &req,
        ProviderEndpoints {
            fal: &fal_url,
            ..ProviderEndpoints::default()
        },
        Duration::ZERO,
        None,
        |p| Ok((p == Provider::Fal).then(|| KEY.into())),
        |_| {},
    )
    .unwrap();
    fal_server.join().unwrap();
    cdn_server.join().unwrap();
    assert_eq!(outcome.sounds.len(), 1);
    assert_eq!(outcome.sounds[0].provenance.provider, Provider::Fal);
    assert_eq!(
        outcome.sounds[0].provenance.effective_model(),
        FAL_AUDIO_TO_AUDIO_MODEL
    );
    assert_eq!(outcome.sounds[0].provenance.seed, Some(77));
    assert!(outcome.sounds[0].path.starts_with(&staging));

    // 2. ElevenLabs free-tempo experimental loop (`loop_audio: true`, `beats_per_bar: None`)
    let mp3 = include_bytes!("../../tests/fixtures/tone.mp3");
    let (eleven_url, eleven_server) = serve(vec![Reply::new(200, mp3)]);
    let mut loop_req = GenerationRequest::new(
        "free_loop".into(),
        "rain on metal".into(),
        Shape::Text,
        staging.clone(),
    );
    loop_req.provider = Provider::ElevenLabs;
    loop_req.options.loop_audio = true;
    loop_req.beats_per_bar = None;
    let outcome = generate_with_endpoints(
        &loop_req,
        ProviderEndpoints {
            elevenlabs: &eleven_url,
            ..ProviderEndpoints::default()
        },
        Duration::ZERO,
        None,
        |p| Ok((p == Provider::ElevenLabs).then(|| KEY.into())),
        |_| {},
    )
    .unwrap();
    let reqs = eleven_server.join().unwrap();
    let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(body["loop"], true);
    assert_eq!(outcome.sounds.len(), 1);
    assert!(outcome.warnings.is_empty());
}
