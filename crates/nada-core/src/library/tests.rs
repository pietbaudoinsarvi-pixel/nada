use super::*;
use crate::{
    Engine, SAMPLE_RATE,
    devices::chimera::Archetype,
    measure::TruePeakMeter,
    project::{
        AudioClip, Bus, Clip, Device, NoteClip, Setting, TidePoint, Track, WarpLink,
        parse_tuned_notes,
    },
    rigs::{CraftEngine, OrganicLayer},
    songkits::SongKitId,
};

const NAM: &str = r#"{
    "version":"0.5.4","architecture":"LSTM","sample_rate":44100,
    "config":{"num_layers":2,"input_size":1,"hidden_size":1},
    "weights":[0.7,-0.1,0.2,0.3,1.1,0.4,-0.6,0.2,0.1,-0.15,0.05,0.3,0.2,-0.3,
               0.3,0.2,-0.1,0.25,1.2,-0.2,0.4,0.3,0.1,0.2,-0.05,-0.3,-0.2,0.35,1.7,-0.06]
}"#;

fn temporary() -> Scratch {
    let parent = std::env::temp_dir().canonicalize().unwrap();
    Scratch(crate::export::create_exclusive_staging_dir(&parent, "nada-library-test").unwrap())
}

fn new(name: &str) -> NewEntry {
    NewEntry {
        name: name.into(),
        origin: LibraryOrigin::Kweek,
        ..NewEntry::default()
    }
}

fn synth() -> Project {
    Project::parse(
        r#"
        key = "D minor"
        order = ["bas"]
        [tracks.bas]
        instrument = { kind = "synth" }
        [[tracks.bas.clips]]
        kind = "notes"
        start_beats = 0.0
        length_beats = 4.0
        notes = "0 38+12.5c 1.5 0.8\n2 45 1.5 0.6"
    "#,
    )
    .unwrap()
}

fn wave(length: usize) -> Vec<Frame> {
    (0..length)
        .map(|i| {
            let phase = i as f32 * (146.83 * std::f32::consts::TAU / SAMPLE_RATE as f32);
            let sample = 0.24 * (phase.sin() + 0.22 * (2.0 * phase).sin());
            [sample, 0.75 * sample]
        })
        .collect()
}

fn save_quick(library: &Library, name: &str) -> LibraryEntry {
    library
        .save_creation(
            new(name),
            &synth(),
            &[],
            None,
            None,
            AssetSource::default(),
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap()
}

#[test]
fn nachtkwik_bundle_survives_move_and_renders_after_collision_free_import() {
    let temp = temporary();
    let source_dir = temp.0.join("original");
    fs::create_dir(&source_dir).unwrap();
    let rig = source_dir.join("night-drive.nam");
    fs::write(&rig, NAM).unwrap();
    let voice = wave(24_000);
    bundle::write_wav(&source_dir.join("voice.wav"), &voice).unwrap();
    let mut source = synth();
    let corners = [
        "voice".into(),
        Archetype::LiquidMercury.key().into(),
        Archetype::QuantumCello.key().into(),
        Archetype::BowedGlass.key().into(),
    ];
    source.sounds.insert(
        "voice".into(),
        Sound {
            file: "voice.wav".into(),
            root_note: Some(50),
            ..Default::default()
        },
    );
    source.sounds.insert(
        "unused".into(),
        Sound {
            file: "absent.wav".into(),
            ..Default::default()
        },
    );
    let bass = source.tracks.get_mut("bas").unwrap();
    bass.instrument = Some(Device {
        kind: "chimera".into(),
        corners: corners.to_vec(),
        ..Default::default()
    });
    bass.clips.push(Clip::Audio(AudioClip {
        sound: "voice".into(),
        start_beats: 2.0,
        ..Default::default()
    }));
    bass.fx.push(Device {
        kind: "neural_amp".into(),
        name: Some("drive".into()),
        model_a: Some(rig.to_str().unwrap().into()),
        model_b: Some("tweed_grit".into()),
        params: BTreeMap::from([("mix".into(), Setting::Number(0.55))]),
        ..Default::default()
    });
    source.order.push("organisch".into());
    source.tracks.insert(
        "organisch".into(),
        Track {
            gain_db: -12.0,
            instrument: Some(Device {
                kind: "bansuri".into(),
                ..Default::default()
            }),
            clips: vec![Clip::Notes(NoteClip {
                start_beats: 0.25,
                length_beats: 3.75,
                notes: "0 62-14c 2.5 0.5".into(),
                ..Default::default()
            })],
            ..Default::default()
        },
    );
    let craft = SoundCraftSpec {
        engine: CraftEngine::Chimera,
        voice_sample_name: Some("voice".into()),
        chimera_corners: corners,
        organic_layer: OrganicLayer::ChimeraFacesMist,
        soul: Some(SongKitId::CannonsHurricane),
        vocal_melody: vec![crate::TunedNote {
            ornament: Default::default(),
            start_beats: 0.25,
            pitch: 62,
            cents: -14.0,
            length_beats: 2.5,
            velocity: 0.5,
        }],
        vocal_rhythm: vec![crate::cadence::SpeechOnset {
            beat: 0.25,
            length_beats: 0.5,
            strength: 0.6,
            pitch_hz: Some(146.83),
        }],
        ..Default::default()
    };
    let library = Library::open(temp.0.join("library")).unwrap();
    let entry = library
        .save_creation(
            new("Nachtkwik"),
            &source,
            &[],
            None,
            Some(&craft),
            AssetSource::from_project(&source_dir),
            None,
        )
        .unwrap();
    assert_eq!(entry.id.as_str(), "n-nachtkwik");
    assert_eq!(entry.peaks.len(), 256);
    let mut reference = vec![[0.0; 2]; 36_000];
    let mut source_render = source.clone();
    source_render.sounds.remove("unused");
    Engine::prepare(&source_render, &source_dir, None)
        .unwrap()
        .render(&mut reference);
    assert!(reference.iter().flatten().any(|sample| sample.abs() > 0.01));
    assert!(reference.iter().flatten().all(|sample| sample.is_finite()));

    let moved = Library::open(temp.0.join("moved")).unwrap();
    fs::rename(
        library.root().join(entry.id.as_str()),
        moved.root().join(entry.id.as_str()),
    )
    .unwrap();
    fs::remove_dir_all(&source_dir).unwrap();
    let (restored, standalone) = moved.get(&entry.id).unwrap();
    assert_eq!(restored.craft.as_ref(), Some(&craft));
    assert_eq!(standalone.sounds.keys().collect::<Vec<_>>(), vec!["voice"]);
    assert_eq!(
        standalone.tracks["bas"].fx[0].model_b.as_deref(),
        Some("tweed_grit")
    );
    let preview = moved.load_preview_frames(&entry.id).unwrap();
    assert!(preview.len() <= 192_000 && preview.iter().flatten().any(|sample| sample.abs() > 0.01));

    let target_dir = temp.0.join("target");
    for media in ["sounds", "rigs"] {
        fs::create_dir_all(target_dir.join(media)).unwrap();
    }
    let old_rig = target_dir.join("rigs/n-night-drive.nam");
    fs::write(&old_rig, b"occupied").unwrap();
    let sound = standalone.sounds["voice"].clone();
    let old_sound = target_dir.join(&sound.file);
    bundle::write_wav(&old_sound, &[[0.0; 2]; 1024]).unwrap();
    let old_bytes = fs::read(&old_sound).unwrap();
    let target = Project {
        key: "C major".into(),
        order: source.order.clone(),
        tracks: source
            .order
            .iter()
            .map(|name| (name.clone(), Track::default()))
            .collect(),
        sounds: BTreeMap::from([("voice".into(), sound)]),
        ..Default::default()
    };
    let prepared = moved
        .apply(&entry.id, &target, Some(&target_dir), LoadMode::AddTracks)
        .unwrap();
    assert_eq!(prepared.added_tracks, ["bas-2", "organisch-2"]);
    assert_eq!(prepared.primary_track.as_deref(), Some("bas-2"));
    assert_eq!(prepared.project.key, target.key);
    assert_eq!(prepared.project.tempo_bpm, target.tempo_bpm);
    assert_eq!(prepared.project.master, target.master);
    let mut expected = craft;
    expected.voice_sample_name = Some("voice-2".into());
    expected.chimera_corners[0] = "voice-2".into();
    assert_eq!(prepared.craft.as_ref(), Some(&expected));
    assert_eq!(prepared.staged_files.len(), 2);
    prepared.materialize_into(&target_dir).unwrap();
    assert_eq!(fs::read(old_sound).unwrap(), old_bytes);
    assert_eq!(fs::read(old_rig).unwrap(), b"occupied");
    let mut actual = vec![[0.0; 2]; reference.len()];
    Engine::prepare(&prepared.project, &target_dir, None)
        .unwrap()
        .render(&mut actual);
    let max_error = actual
        .iter()
        .zip(&reference)
        .flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()])
        .fold(0.0_f32, f32::max);
    assert!(max_error < 1e-6, "render changed by {max_error}");
}

#[test]
fn dependency_closure_and_import_remap_sidechains_returns_links_and_automation() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut source = synth();
    for name in ["motion", "key", "unrelated"] {
        source.order.push(name.into());
        source.tracks.insert(name.into(), Track::default());
    }
    source.returns.insert(
        "hall".into(),
        Bus {
            fx: vec![Device {
                kind: "compressor".into(),
                name: Some("duck".into()),
                sidechain: Some("key".into()),
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    source.return_order.push("hall".into());
    let track = source.tracks.get_mut("bas").unwrap();
    track.sends.insert("hall".into(), -9.0);
    track.automation.insert(
        "sends.hall.gain_db".into(),
        vec![(0.0, Setting::Number(-10.0))],
    );
    track.fx.push(Device {
        kind: "compressor".into(),
        name: Some("duck".into()),
        sidechain: Some("motion".into()),
        ..Default::default()
    });
    source.links.push(WarpLink {
        from: "motion".into(),
        to: "bas".into(),
        ..Default::default()
    });
    source.links.push(WarpLink {
        from: "bas".into(),
        to: "unrelated".into(),
        ..Default::default()
    });
    source.tide.push(TidePoint {
        beat: 4.0,
        value: 0.8,
        snap: true,
    });
    source.warp = 0.2;
    source.alive = 0.1;
    source.field_gravity = 0.3;
    source.light = 0.4;
    source.warp_bars = 18.0;
    let entry = library
        .save_creation(
            new("Routing"),
            &source,
            &["bas".into()],
            None,
            None,
            AssetSource::default(),
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
    let (_, saved) = library.get(&entry.id).unwrap();
    assert_eq!(saved.order, ["bas", "motion", "key"]);
    assert_eq!(saved.return_order, ["hall"]);
    assert_eq!(saved.tide, source.tide);
    assert_eq!(
        (
            saved.warp,
            saved.alive,
            saved.field_gravity,
            saved.light,
            saved.warp_bars
        ),
        (0.2, 0.1, 0.3, 0.4, 18.0)
    );
    assert_eq!(saved.links, source.links[..1]);
    let import = library
        .apply(&entry.id, &source, None, LoadMode::AddTracks)
        .unwrap();
    let bass = &import.project.tracks["bas-2"];
    assert_eq!(bass.fx[0].sidechain.as_deref(), Some("motion-2"));
    assert_eq!(bass.sends["hall-2"], -9.0);
    assert!(bass.automation.contains_key("sends.hall-2.gain_db"));
    assert_eq!(
        import.project.returns["hall-2"].fx[0].sidechain.as_deref(),
        Some("key-2")
    );
    assert_eq!(import.project.links.last().unwrap().to, "bas-2");
}

#[test]
fn import_remaps_roll_sources_and_detaches_accent_only_bundles() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let source = Project::parse(
        "order=['kit','Rolaccent']\n[tracks.kit.instrument]\nkind='kit'\n[tracks.Rolaccent.instrument]\nkind='kit'\n[tracks.Rolaccent.roll_accent]\nsource_track='kit'",
    ).unwrap();
    for (tracks, expected) in [
        (vec!["kit".into(), "Rolaccent".into()], Some("kit-2")),
        (vec!["Rolaccent".into()], None),
    ] {
        let entry = library
            .save_creation(
                new("Rolaccent"),
                &source,
                &tracks,
                None,
                None,
                AssetSource::default(),
                Some(&[[0.0; 2]; 8]),
            )
            .unwrap();
        let import = library
            .apply(&entry.id, &source, None, LoadMode::AddTracks)
            .unwrap();
        assert_eq!(
            import.project.tracks["Rolaccent-2"]
                .roll_accent
                .as_ref()
                .map(|roll| roll.source_track.as_str()),
            expected,
        );
        assert_eq!(
            import.project.tracks["Rolaccent"]
                .roll_accent
                .as_ref()
                .unwrap()
                .source_track,
            "kit",
        );
    }
}

#[test]
fn cut_out_shifts_overlaps_and_bakes_the_correct_audio_phase() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut source = synth();
    let original = wave(12_000);
    source.sounds.insert(
        "voice".into(),
        Sound {
            file: "unsaved.wav".into(),
            ..Default::default()
        },
    );
    let notes = &mut source.tracks.get_mut("bas").unwrap().clips;
    let Clip::Notes(notes_clip) = &mut notes[0] else {
        panic!("note clip")
    };
    notes_clip.notes = "0 38+12.5c 0.75 0.8".into();
    notes_clip.loop_beats = Some(1.0);
    notes.push(Clip::Audio(AudioClip {
        sound: "voice".into(),
        length_beats: 4.0,
        loop_on: true,
        reverse: true,
        ..Default::default()
    }));
    let entry = library
        .save_creation(
            new("Uitsnede"),
            &source,
            &[],
            Some((0.75, 2.5)),
            None,
            AssetSource {
                project_dir: None,
                memory_frames: BTreeMap::from([("voice".into(), original.as_slice())]),
            },
            None,
        )
        .unwrap();
    let (_, project) = library.get(&entry.id).unwrap();
    assert_eq!(entry.duration_s, 0.875);
    let track = &project.tracks["bas"];
    let note_data: Vec<_> = track
        .clips
        .iter()
        .filter_map(|clip| {
            if let Clip::Notes(clip) = clip {
                Some(clip)
            } else {
                None
            }
        })
        .collect();
    assert!(note_data.iter().any(|clip| {
        parse_tuned_notes(&clip.notes)
            .unwrap()
            .iter()
            .any(|n| n.cents == 12.5)
    }));
    let Clip::Audio(audio) = &track.clips.last().unwrap() else {
        panic!("audio clip");
    };
    assert_eq!((audio.start_beats, audio.length_beats), (0.0, 1.75));
    assert_eq!(project.sounds.len(), 1);
    let path = library
        .root()
        .join(entry.id.as_str())
        .join(&project.sounds[&audio.sound].file);
    let sliced = crate::audio::decode_wav(&path, "cut").unwrap();
    assert_eq!(sliced.len(), 42_000);
    assert_eq!(sliced[1190], original[11_999 - 7190]);
}

#[test]
fn replacement_keeps_clips_and_mix_and_never_introduces_an_archetype_shadow() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut creation = synth();
    let collision = Archetype::LiquidMercury.key();
    creation.sounds.insert(
        collision.into(),
        Sound {
            file: "take.wav".into(),
            ..Default::default()
        },
    );
    creation.tracks.get_mut("bas").unwrap().instrument = Some(Device {
        kind: "sampler".into(),
        sound: Some(collision.into()),
        ..Default::default()
    });
    let frames = wave(5000);
    let entry = library
        .save_creation(
            new("Kwik"),
            &creation,
            &[],
            None,
            None,
            AssetSource {
                project_dir: None,
                memory_frames: BTreeMap::from([(collision.into(), frames.as_slice())]),
            },
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
    let mut target = synth();
    target.returns.insert("room".into(), Bus::default());
    let original = target.tracks.get_mut("bas").unwrap();
    original.gain_db = -4.5;
    original.pan = -0.22;
    original.sends.insert("room".into(), -11.0);
    let original = original.clone();
    let loaded = library
        .apply(
            &entry.id,
            &target,
            None,
            LoadMode::ReplaceTrackSound {
                track_name: "bas".into(),
            },
        )
        .unwrap();
    let track = &loaded.project.tracks["bas"];
    assert_eq!(track.clips, original.clips);
    assert_eq!(track.gain_db, original.gain_db);
    assert_eq!(track.pan, original.pan);
    assert_eq!(track.sends, original.sends);
    assert_eq!(
        track.instrument.as_ref().unwrap().sound.as_deref(),
        Some("liquid_mercury-2")
    );
    assert!(!loaded.project.sounds.contains_key(collision));
}

#[test]
fn concurrent_saves_collide_safely_and_corrupt_neighbors_become_warnings() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut ids = std::thread::scope(|scope| {
        let a = scope.spawn(|| save_quick(&library, "Nachtkwik"));
        let b = scope.spawn(|| save_quick(&library, "Nachtkwik"));
        [a.join().unwrap().id, b.join().unwrap().id]
    });
    ids.sort();
    assert_eq!(
        ids.map(|id| id.to_string()),
        ["n-nachtkwik", "n-nachtkwik-2"]
    );
    let occupied = library.root().join("n-empty");
    fs::create_dir(&occupied).unwrap();
    let saved = save_quick(&library, "Empty");
    assert_eq!(saved.id.as_str(), "n-empty-2");
    assert_eq!(fs::read_dir(occupied).unwrap().count(), 0);

    let corrupt = library.root().join("n-broken");
    fs::create_dir(&corrupt).unwrap();
    fs::write(corrupt.join(ENTRY), b"broken").unwrap();
    let id = "n-nachtkwik".parse().unwrap();
    let entry = library
        .patch(
            &id,
            MetaPatch {
                favorite: Some(true),
                tags: Some(vec!["Bas".into(), "Glas".into()]),
                notes: Some("Zilveren tegenstem".into()),
                detail: Some("Tegenspel".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let (entries, warnings) = library
        .list(&LibraryFilter {
            query: Some("TEGENSTEM".into()),
            tags: vec!["bas".into(), "glas".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(entries, [entry]);
    assert_eq!(warnings.len(), 2);
    library.delete(&"n-broken".parse().unwrap()).unwrap();
    assert!(!corrupt.exists());
}

#[test]
fn recents_keep_twenty_and_promote_by_rename_with_metadata_and_collisions() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let project = synth();
    for n in 0..22 {
        library
            .save_recent_creation(
                new(&format!("Bas {n:02}")),
                &project,
                &[],
                None,
                None,
                AssetSource::default(),
                Some(&[[0.0; 2]; 8]),
            )
            .unwrap();
    }
    let (entries, warnings) = library.list_recent().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(entries.len(), 20);
    assert_eq!(entries[0].name, "Bas 21");
    assert_eq!(entries.last().unwrap().name, "Bas 02");
    let id = &entries[0].id;
    let old = library.get_recent(id).unwrap();
    let pending = library
        .apply_recent(id, &Project::default(), None, LoadMode::NewProject)
        .unwrap();
    assert_eq!(pending.project, old.1);
    assert_eq!(library.load_recent_preview_frames(id).unwrap().len(), 8);
    save_quick(&library, "Nachtkwik");
    let promoted = library
        .promote_recent(id, Some("Nachtkwik".into()))
        .unwrap();
    assert!(promoted.favorite);
    assert_eq!(promoted.id.as_str(), "n-nachtkwik-2");
    assert_eq!(library.get(&promoted.id).unwrap().0, promoted);
    assert!(matches!(
        library.get_recent(id),
        Err(LibraryError::NotFound(_))
    ));
    assert_eq!(library.list_recent().unwrap().0.len(), 19);
    library.delete_recent(&entries[1].id).unwrap();
    assert_eq!(library.list_recent().unwrap().0.len(), 18);
}

#[test]
fn silence_stays_silent_and_previews_reject_nonfinite_samples_and_limit_true_peak() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let silent = save_quick(&library, "Stilte");
    assert_eq!(silent.peaks, vec![0; 256]);
    assert_eq!(
        &*library.load_preview_frames(&silent.id).unwrap(),
        &[[0.0; 2]; 8]
    );
    let input = vec![[4.0, -4.0]; 193_000];
    let loud = library
        .save_sample(new("Luid"), SampleInput::Frames(&input), &Sound::default())
        .unwrap();
    let preview = library.load_preview_frames(&loud.id).unwrap();
    assert_eq!(preview.len(), 192_000);
    assert_eq!(
        (preview[0], preview[preview.len() - 1]),
        ([0.0; 2], [0.0; 2])
    );
    let mut meter = TruePeakMeter::new();
    for frame in preview.iter() {
        meter.add_frame(frame.map(f64::from));
    }
    assert!(meter.finish() <= 10.0_f64.powf(-1.0 / 20.0) + 1e-7);
    let failure = library.save_sample(
        new("Ongeldig"),
        SampleInput::Frames(&[[f32::NAN, 1.0]]),
        &Sound::default(),
    );
    assert!(matches!(failure, Err(LibraryError::InvalidInput(_))));
    let failure = library.save_creation(
        new("Ongeldig"),
        &synth(),
        &[],
        None,
        None,
        AssetSource::default(),
        Some(&[[f32::INFINITY, 0.0]]),
    );
    assert!(matches!(failure, Err(LibraryError::InvalidInput(_))));
    assert_eq!(library.list(&LibraryFilter::default()).unwrap().0.len(), 2);
    assert_eq!(
        fs::read_dir(library.root().join(".staging"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn invalid_ids_and_symlinks_are_rejected_without_touching_the_target() {
    for id in [
        "n-..",
        "n-a/../b",
        "n-a\\b",
        "n--a",
        "n-a-",
        "n-A",
        "n-é",
        "a",
        &format!("n-{}", "x".repeat(63)),
    ] {
        assert!(
            matches!(id.parse::<LibraryId>(), Err(LibraryError::InvalidId(_))),
            "{id}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let temp = temporary();
        let library = Library::open(temp.0.join("library")).unwrap();
        let outside = temp.0.join("outside");
        fs::create_dir(&outside).unwrap();
        let id = "n-alias".parse::<LibraryId>().unwrap();
        symlink(&outside, library.root().join(id.as_str())).unwrap();
        assert!(matches!(library.get(&id), Err(LibraryError::UnsafePath(_))));
        assert!(matches!(
            library.delete(&id),
            Err(LibraryError::UnsafePath(_))
        ));
        assert!(outside.is_dir());

        let wav = outside.join("take.wav");
        bundle::write_wav(&wav, &[[0.0; 2]; 8]).unwrap();
        let alias = temp.0.join("alias.wav");
        symlink(&wav, &alias).unwrap();
        assert!(matches!(
            library.save_sample(new("Alias"), SampleInput::File(&alias), &Sound::default()),
            Err(LibraryError::UnsafePath(_))
        ));

        let mut source = synth();
        let rig = outside.join("take.nam");
        fs::write(&rig, NAM).unwrap();
        let rig_alias = temp.0.join("alias.nam");
        symlink(rig, &rig_alias).unwrap();
        source.tracks.get_mut("bas").unwrap().fx.push(Device {
            kind: "neural_amp".into(),
            name: Some("drive".into()),
            model_a: Some(rig_alias.to_string_lossy().into_owned()),
            ..Default::default()
        });
        assert!(matches!(
            library.save_creation(
                new("Alias"),
                &source,
                &[],
                None,
                None,
                AssetSource::default(),
                None
            ),
            Err(LibraryError::UnsafePath(_))
        ));

        let entry = library
            .save_sample(new("Take"), SampleInput::File(&wav), &Sound::default())
            .unwrap();
        let project = Project::default();
        let target = temp.0.join("target");
        let prepared = library
            .apply(&entry.id, &project, Some(&target), LoadMode::ImportSample)
            .unwrap();
        fs::create_dir(&target).unwrap();
        symlink(&outside, target.join("sounds")).unwrap();
        assert!(matches!(
            prepared.materialize_into(&target),
            Err(LibraryError::UnsafePath(_))
        ));
        assert!(wav.is_file());
    }
}

#[test]
fn killed_writer_leaves_only_invisible_staging_and_open_sweeps_stale_entries() {
    use std::{
        io::BufRead,
        process::{Command, Stdio},
    };
    const CHILD: &str = "NADA_LIBRARY_KILL_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let library = Library::open_default().unwrap();
        let mut entry = new("Onvoltooid").entry(LibraryKind::Creation).unwrap();
        let stage = library.stage(&entry.id).unwrap();
        bundle::write_creation(
            &stage.0,
            &mut entry,
            &synth(),
            &[],
            None,
            None,
            AssetSource::default(),
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
        library.write_entry(&stage.0, &entry).unwrap();
        sync_dir(&stage.0).unwrap();
        eprintln!("ready");
        loop {
            std::thread::park();
        }
    }
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "library::tests::killed_writer_leaves_only_invisible_staging_and_open_sweeps_stale_entries", "--nocapture"])
        .env("NADA_LIBRARY_DIR", library.root()).env(CHILD, "1")
        .stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let ready = io::BufReader::new(stderr).lines().next().unwrap().unwrap();
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    assert_eq!(ready, "ready");
    assert!(
        library
            .list(&LibraryFilter::default())
            .unwrap()
            .0
            .is_empty()
    );
    for name in [".staging", ".trash"] {
        let parent = library.root().join(name);
        let old = if name == ".staging" {
            fs::read_dir(&parent)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
        } else {
            let path = parent.join("n-old.1");
            fs::create_dir(&path).unwrap();
            path
        };
        #[cfg(unix)]
        let dir_handle = fs::File::open(&old).unwrap();
        #[cfg(windows)]
        let dir_handle = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
            fs::OpenOptions::new()
                .access_mode(FILE_WRITE_ATTRIBUTES)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(&old)
                .unwrap()
        };
        dir_handle
            .set_modified(SystemTime::now() - Duration::from_secs(3601))
            .unwrap();
    }
    let reopened = Library::open(library.root()).unwrap();
    for name in [".staging", ".trash"] {
        assert_eq!(fs::read_dir(reopened.root().join(name)).unwrap().count(), 0);
    }
}

#[test]
fn import_retains_stock_chimera_dna_when_an_old_target_uses_that_sound_name() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut source = synth();
    let stock = Archetype::LiquidMercury;
    let key = stock.key();
    let corners = [key, "quantum_cello", "bowed_glass", "breath_voice"].map(str::to_owned);
    source.tracks.get_mut("bas").unwrap().instrument = Some(Device {
        kind: "chimera".into(),
        corners: corners.to_vec(),
        ..Default::default()
    });
    let craft = SoundCraftSpec {
        engine: CraftEngine::Chimera,
        chimera_corners: corners,
        ..Default::default()
    };
    let entry = library
        .save_creation(
            new("Kwikglas"),
            &source,
            &[],
            None,
            Some(&craft),
            AssetSource::default(),
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
    let target_dir = temp.0.join("target");
    fs::create_dir(&target_dir).unwrap();
    bundle::write_wav(&target_dir.join("custom.wav"), &wave(4096)).unwrap();
    let mut target = source;
    target.sounds.insert(
        key.into(),
        Sound {
            file: "custom.wav".into(),
            ..Default::default()
        },
    );
    let import = library
        .apply(&entry.id, &target, Some(&target_dir), LoadMode::AddTracks)
        .unwrap();
    let assets = crate::Assets::load(&import.project, &target_dir).unwrap();
    let original = &import.project.tracks["bas"]
        .instrument
        .as_ref()
        .unwrap()
        .corners[0];
    let imported = &import.project.tracks["bas-2"]
        .instrument
        .as_ref()
        .unwrap()
        .corners[0];
    assert_eq!(original, key);
    assert_eq!(import.craft.as_ref().unwrap().chimera_corners[0], *imported);
    assert!(!Arc::ptr_eq(
        &assets.chimera_corner(&import.project, original).unwrap(),
        &stock.dna()
    ));
    assert!(Arc::ptr_eq(
        &assets.chimera_corner(&import.project, imported).unwrap(),
        &stock.dna()
    ));
}

#[test]
fn missing_assets_have_locations_and_failed_materialization_rolls_back() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let mut project = synth();
    project.tracks.get_mut("bas").unwrap().fx.push(Device {
        kind: "neural_amp".into(),
        name: Some("drive".into()),
        model_a: Some(temp.0.join("absent.nam").to_string_lossy().into_owned()),
        ..Default::default()
    });
    let error = library
        .save_creation(
            new("Missing"),
            &project,
            &[],
            None,
            None,
            AssetSource::default(),
            None,
        )
        .unwrap_err();
    assert!(
        matches!(error, LibraryError::MissingAsset { field, .. } if field == "tracks.bas.fx[0].model_a")
    );

    let nam = temp.0.join("drive.nam");
    fs::write(&nam, NAM).unwrap();
    let bass = project.tracks.get_mut("bas").unwrap();
    bass.instrument = Some(Device {
        kind: "sampler".into(),
        sound: Some("take".into()),
        ..Default::default()
    });
    bass.fx[0].model_a = Some(nam.to_string_lossy().into_owned());
    project.sounds.insert(
        "take".into(),
        Sound {
            file: "take.wav".into(),
            ..Default::default()
        },
    );
    let entry = library
        .save_creation(
            new("Import"),
            &project,
            &[],
            None,
            None,
            AssetSource {
                project_dir: None,
                memory_frames: BTreeMap::from([("take".into(), &[[0.1; 2]; 1024][..])]),
            },
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
    let target = temp.0.join("target");
    let prepared = library
        .apply(
            &entry.id,
            &Project::default(),
            Some(&target),
            LoadMode::AddTracks,
        )
        .unwrap();
    let last = target.join(&prepared.staged_files[1].rel_path);
    fs::create_dir_all(last.parent().unwrap()).unwrap();
    fs::write(&last, b"concurrent writer").unwrap();
    assert!(prepared.materialize_into(&target).is_err());
    assert_eq!(fs::read(last).unwrap(), b"concurrent writer");
    assert!(!target.join(&prepared.staged_files[0].rel_path).exists());
}

#[test]
fn an_interrupted_promotion_leaves_a_readable_recent_item_that_can_be_retried() {
    let temp = temporary();
    let library = Library::open(temp.0.join("library")).unwrap();
    let recent = library
        .save_recent_creation(
            new("Los"),
            &synth(),
            &[],
            None,
            None,
            AssetSource::default(),
            Some(&[[0.0; 2]; 8]),
        )
        .unwrap();
    let path = library.bundle_dir(&recent.id, true).unwrap();
    fs::hard_link(path.join(ENTRY), path.join(RECENT_ENTRY)).unwrap();
    let mut pending = recent.clone();
    pending.name = "Vast".into();
    pending.favorite = true;
    pending.id = "n-vast".parse().unwrap();
    library.write_entry(&path, &pending).unwrap();
    assert_eq!(
        library.list_recent().unwrap().0,
        std::slice::from_ref(&recent)
    );
    assert!(
        library
            .list(&LibraryFilter::default())
            .unwrap()
            .0
            .is_empty()
    );
    assert_eq!(
        library
            .promote_recent(&recent.id, Some("Vast".into()))
            .unwrap(),
        pending
    );
}

#[test]
fn old_craft_tables_receive_default_values_and_use_stable_songkit_slugs() {
    let old: SoundCraftSpec = toml::from_str("engine = 'chimera'\nsoul = 'miles_davis'").unwrap();
    assert_eq!(
        old,
        SoundCraftSpec {
            engine: CraftEngine::Chimera,
            soul: Some(SongKitId::MilesDavisModal),
            ..Default::default()
        }
    );
    let encoded = toml::to_string(&old).unwrap();
    assert!(encoded.contains("soul = \"miles_davis\""));
    assert_eq!(toml::from_str::<SoundCraftSpec>(&encoded).unwrap(), old);
}
