use super::*;
use crate::test_http::{Reply, part, serve, started};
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

#[test]
fn auto_picks_capability_and_available_key() {
    let mut request =
        GenerationRequest::new("riff".into(), "sitar".into(), Shape::Text, ".".into());
    let both = |_| Ok(Some(KEY.into()));
    let eleven = |provider| Ok((provider == Provider::ElevenLabs).then(|| KEY.into()));
    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::Stability
    );
    assert_eq!(
        select_provider(&request, eleven).unwrap().0,
        Provider::ElevenLabs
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
    request.shape = Shape::Sketch {
        voice: "hum.wav".into(),
    };
    request.options.seconds = Some(0.5);
    assert_eq!(
        select_provider(&request, both).unwrap().0,
        Provider::Stability
    );
    request.provider = Provider::ElevenLabs;
    assert!(select_provider(&request, both).is_err());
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
fn variations_wrap_distinct_seeds_and_save_without_overwriting() {
    let scratch = Scratch::new();
    let audio = Audio::from_stereo(vec![[0.1, -0.1]; 4_800])
        .unwrap()
        .to_wav()
        .unwrap();
    let (url, server) = serve(vec![
        started(),
        Reply::new(200, audio.clone()),
        started(),
        Reply::new(200, audio),
    ]);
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
    assert_eq!(
        part(&requests[0], "seed"),
        Some(MAX_SEED.to_string().as_bytes())
    );
    assert_eq!(part(&requests[2], "seed"), Some(b"1".as_slice()));
}

#[test]
fn a_failed_variation_does_not_leave_partial_files() {
    let scratch = Scratch::new();
    let audio = Audio::from_stereo(vec![[0.1, -0.1]; 4_800])
        .unwrap()
        .to_wav()
        .unwrap();
    let (url, server) = serve(vec![
        started(),
        Reply::new(200, audio),
        Reply::new(429, b"{}"),
    ]);
    let request = GenerationRequest::new(
        "take".into(),
        "a steel pluck".into(),
        Shape::Variations {
            source: None,
            count: NonZeroU8::new(2).unwrap(),
        },
        scratch.0.clone(),
    );
    assert!(generate_at(&request, &url, "", Duration::ZERO, |_| Ok(Some(KEY.into()))).is_err());
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    server.join().unwrap();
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
