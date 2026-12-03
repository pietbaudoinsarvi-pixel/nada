use super::bundle::{
    asset_in_bundle, each_device_mut, remap, rewrite_rigs, rig_references, sound_references,
};
use super::*;
use crate::{
    Session,
    devices::chimera::{ARCHETYPE_PREFIX, Archetype},
    project::Clip,
};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub enum LoadMode {
    AddTracks,
    ReplaceTrackSound { track_name: String },
    ImportSample,
    NewProject,
}

#[derive(Clone, Debug)]
pub struct StagedAsset {
    pub rel_path: PathBuf,
    pub source_path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct PreparedImport {
    pub project: Project,
    pub added_tracks: Vec<String>,
    pub primary_track: Option<String>,
    pub imported_sound: Option<String>,
    pub craft: Option<SoundCraftSpec>,
    pub staged_files: Vec<StagedAsset>,
}

impl PreparedImport {
    /// Write every asset under a fresh name and validate the resulting project on disk.
    /// The caller can then commit the project as one revision.
    pub fn materialize_into(&self, target_dir: &Path) -> Result<Vec<PathBuf>> {
        let target_dir = at(target_dir, std::path::absolute(target_dir))?;
        ensure_dir(&target_dir)?;
        let mut published = Vec::new();
        let result = (|| {
            for file in &self.staged_files {
                if !is_bundled_path(&file.rel_path, "sounds", "wav")
                    && !is_bundled_path(&file.rel_path, "rigs", "nam")
                {
                    return Err(LibraryError::UnsafePath(file.rel_path.clone()));
                }
                let dest = target_dir.join(&file.rel_path);
                let parent = dest.parent().expect("asset path has a media directory");
                ensure_dir(parent)?;
                let temp = parent.join(format!(".library-{}.tmp", nonce()));
                let _scratch = Scratch(temp.clone());
                copy_fresh(&file.source_path, &temp)?;
                // A hard link publishes a fully written file while refusing any collision.
                at(&dest, fs::hard_link(&temp, &dest))?;
                published.push(dest.clone());
                sync_dir(parent)?;
            }
            sync_dir(&target_dir)?;
            let text = self
                .project
                .to_text()
                .map_err(LibraryError::InvalidProject)?;
            Session::from_text(&target_dir, &text).map_err(LibraryError::InvalidProject)?;
            Ok(())
        })();
        if let Err(error) = result {
            for file in &published {
                let _ = fs::remove_file(file);
            }
            return Err(error);
        }
        Ok(published)
    }
}

impl Library {
    pub fn apply(
        &self,
        id: &LibraryId,
        target: &Project,
        target_dir: Option<&Path>,
        mode: LoadMode,
    ) -> Result<PreparedImport> {
        self.apply_from(id, target, target_dir, mode, false)
    }

    pub fn apply_recent(
        &self,
        id: &LibraryId,
        target: &Project,
        target_dir: Option<&Path>,
        mode: LoadMode,
    ) -> Result<PreparedImport> {
        self.apply_from(id, target, target_dir, mode, true)
    }

    fn apply_from(
        &self,
        id: &LibraryId,
        target: &Project,
        target_dir: Option<&Path>,
        mode: LoadMode,
        recent: bool,
    ) -> Result<PreparedImport> {
        let dir = self.bundle_dir(id, recent)?;
        let (entry, mut incoming) = bundle::read(&dir, id, recent, true)?;
        let mut import = PreparedImport {
            project: target.clone(),
            added_tracks: Vec::new(),
            primary_track: entry.primary_track,
            imported_sound: entry.sample_sound,
            craft: entry.craft,
            staged_files: Vec::new(),
        };

        if matches!(mode, LoadMode::NewProject) {
            let tracks = &incoming.order;
            for track in incoming.tracks.values_mut() {
                if track
                    .roll_accent
                    .as_ref()
                    .is_some_and(|roll| !tracks.contains(&roll.source_track))
                {
                    track.roll_accent = None;
                }
            }
            let empty = Project::default();
            let files = stage_media(
                &dir,
                &mut incoming,
                import.craft.as_mut(),
                &empty,
                target_dir,
            )?;
            import.added_tracks = incoming.order.clone();
            import.project = incoming;
            import.staged_files = files;
            return Ok(import);
        }

        match (&mode, entry.kind) {
            (LoadMode::AddTracks | LoadMode::ReplaceTrackSound { .. }, LibraryKind::Creation)
            | (LoadMode::ImportSample, LibraryKind::Sample) => (),
            _ => {
                return Err(LibraryError::InvalidInput(
                    "Load mode is incompatible with the Library entry kind".into(),
                ));
            }
        }

        if let LoadMode::ReplaceTrackSound { track_name } = &mode {
            if !target.tracks.contains_key(track_name) {
                return Err(LibraryError::InvalidInput(format!(
                    "No target track named {track_name:?}"
                )));
            }
            let primary = import
                .primary_track
                .as_ref()
                .and_then(|name| incoming.tracks.get(name))
                .ok_or_else(|| {
                    LibraryError::InvalidInput("Creation has no primary track".into())
                })?;
            incoming = Project {
                sounds: incoming.sounds.clone(),
                tracks: BTreeMap::from([(
                    track_name.clone(),
                    crate::project::Track {
                        instrument: primary.instrument.clone(),
                        fx: primary.fx.clone(),
                        ..Default::default()
                    },
                )]),
                ..Project::default()
            };
            let old_name = import.primary_track.replace(track_name.clone()).unwrap();
            for device in each_device_mut(&mut incoming) {
                if device.sidechain.as_ref() == Some(&old_name) {
                    device.sidechain = Some(track_name.clone());
                }
            }
            let used = sound_references(&incoming, &incoming.sounds, import.craft.as_ref(), false);
            incoming.sounds.retain(|name, _| used.contains_key(name));
        } else if matches!(mode, LoadMode::ImportSample) {
            let sound = import.imported_sound.as_ref().expect("validated sample");
            incoming.sounds.retain(|name, _| name == sound);
            incoming.tracks.clear();
            incoming.returns.clear();
            incoming.master = Default::default();
        }

        let reserved = Archetype::ALL
            .into_iter()
            .map(|archetype| archetype.key().to_owned());
        let mut sound_names: BTreeSet<_> = target.sounds.keys().cloned().chain(reserved).collect();
        let sounds = incoming
            .sounds
            .keys()
            .map(|name| (name.clone(), unique_name(name, &mut sound_names)))
            .collect();
        rewrite_sounds(
            &mut incoming,
            import.craft.as_mut(),
            &sounds,
            &target.sounds,
        );
        if let Some(name) = &mut import.imported_sound {
            remap(name, &sounds);
        }
        import.staged_files = stage_media(
            &dir,
            &mut incoming,
            import.craft.as_mut(),
            target,
            target_dir,
        )?;

        match mode {
            LoadMode::AddTracks => {
                let tracks = rewrite_tracks(&mut incoming, target);
                if let Some(name) = &mut import.primary_track {
                    remap(name, &tracks);
                }
                import.added_tracks = incoming.order.clone();
                import.project.return_order = target
                    .ordered_returns()
                    .cloned()
                    .chain(incoming.ordered_returns().cloned())
                    .collect();
                import.project.order.extend(incoming.order);
                import.project.tracks.extend(incoming.tracks);
                import.project.returns.extend(incoming.returns);
                import.project.links.extend(incoming.links);
            }
            LoadMode::ReplaceTrackSound { track_name } => {
                let source = incoming.tracks.remove(&track_name).unwrap();
                let track = import.project.tracks.get_mut(&track_name).unwrap();
                track.instrument = source.instrument;
                track.fx = source.fx;
            }
            LoadMode::ImportSample => (),
            LoadMode::NewProject => unreachable!(),
        }
        import.project.sounds.extend(incoming.sounds);
        import
            .project
            .validate()
            .map_err(LibraryError::InvalidProject)?;
        Ok(import)
    }
}

fn unique_name(base: &str, taken: &mut BTreeSet<String>) -> String {
    if taken.insert(base.into()) {
        return base.into();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|name| taken.insert(name.clone()))
        .unwrap()
}

fn rewrite_sounds(
    project: &mut Project,
    craft: Option<&mut SoundCraftSpec>,
    names: &BTreeMap<String, String>,
    target_sounds: &BTreeMap<String, Sound>,
) {
    project.sounds = std::mem::take(&mut project.sounds)
        .into_iter()
        .map(|(name, sound)| (names[&name].clone(), sound))
        .collect();
    for device in each_device_mut(project) {
        if let Some(sound) = &mut device.sound {
            remap(sound, names);
        }
        for pad in device.pads.values_mut() {
            remap(&mut pad.sound, names);
        }
        rewrite_corners(&mut device.corners, names, target_sounds);
    }
    for track in project.tracks.values_mut() {
        for clip in &mut track.clips {
            if let Clip::Audio(clip) = clip {
                remap(&mut clip.sound, names);
            }
        }
    }
    if let Some(craft) = craft {
        for sound in [&mut craft.sample_name, &mut craft.voice_sample_name]
            .into_iter()
            .flatten()
        {
            remap(sound, names);
        }
        rewrite_corners(&mut craft.chimera_corners, names, target_sounds);
    }
}

fn rewrite_corners(
    corners: &mut [String],
    names: &BTreeMap<String, String>,
    target_sounds: &BTreeMap<String, Sound>,
) {
    for corner in corners {
        if let Some(name) = names.get(corner) {
            corner.clone_from(name);
        } else if target_sounds.contains_key(corner) && Archetype::from_key(corner).is_some() {
            *corner = format!("{ARCHETYPE_PREFIX}{corner}");
        }
    }
}

fn rewrite_tracks(project: &mut Project, target: &Project) -> BTreeMap<String, String> {
    let mut track_names: BTreeSet<_> = target.tracks.keys().cloned().collect();
    let mut return_names: BTreeSet<_> = target.returns.keys().cloned().collect();
    let tracks: BTreeMap<_, _> = project
        .order
        .iter()
        .map(|name| (name.clone(), unique_name(name, &mut track_names)))
        .collect();
    let returns: BTreeMap<_, _> = project
        .ordered_returns()
        .map(|name| (name.clone(), unique_name(name, &mut return_names)))
        .collect();
    for device in each_device_mut(project) {
        if let Some(sidechain) = &mut device.sidechain {
            remap(sidechain, &tracks);
        }
    }
    for name in &mut project.order {
        remap(name, &tracks);
    }
    for name in &mut project.return_order {
        remap(name, &returns);
    }
    for link in &mut project.links {
        remap(&mut link.from, &tracks);
        remap(&mut link.to, &tracks);
    }
    project.tracks = std::mem::take(&mut project.tracks)
        .into_iter()
        .map(|(name, mut track)| {
            track.roll_accent = track.roll_accent.and_then(|mut roll| {
                roll.source_track
                    .clone_from(tracks.get(&roll.source_track)?);
                Some(roll)
            });
            track.sends = std::mem::take(&mut track.sends)
                .into_iter()
                .map(|(bus, value)| (returns[&bus].clone(), value))
                .collect();
            track.automation = std::mem::take(&mut track.automation)
                .into_iter()
                .map(|(target, values)| {
                    let target = target
                        .strip_prefix("sends.")
                        .and_then(|rest| rest.strip_suffix(".gain_db"))
                        .map_or(target.clone(), |bus| {
                            format!("sends.{}.gain_db", returns[bus])
                        });
                    (target, values)
                })
                .collect();
            (tracks[&name].clone(), track)
        })
        .collect();
    project.returns = std::mem::take(&mut project.returns)
        .into_iter()
        .map(|(name, bus)| (returns[&name].clone(), bus))
        .collect();
    tracks
}

fn stage_media(
    source: &Path,
    project: &mut Project,
    craft: Option<&mut SoundCraftSpec>,
    target: &Project,
    target_dir: Option<&Path>,
) -> Result<Vec<StagedAsset>> {
    let dest = target_dir
        .map(|dir| at(dir, std::path::absolute(dir)))
        .transpose()?;
    let mut taken: BTreeSet<String> = target
        .sounds
        .values()
        .map(|sound| sound.file.to_ascii_lowercase())
        .chain(
            rig_references(target, None)
                .into_keys()
                .map(|rig| rig.to_ascii_lowercase()),
        )
        .collect();
    if let Some(dest) = &dest {
        for media in ["sounds", "rigs"] {
            let path = dest.join(media);
            if exists(&path)? {
                check_path(&path, true)?;
                for entry in at(&path, fs::read_dir(&path))? {
                    let entry = at(&path, entry)?;
                    taken.insert(format!(
                        "{media}/{}",
                        entry.file_name().to_string_lossy().to_ascii_lowercase()
                    ));
                }
            }
        }
    }

    let mut files = Vec::new();
    let mut stage = |relative: &str, media: &str, extension: &str| -> Result<String> {
        let source_path = asset_in_bundle(source, relative, media, extension)?;
        let stem = source_path
            .file_stem()
            .and_then(OsStr::to_str)
            .unwrap_or("n-item");
        let relative = (1..)
            .map(|n| {
                let leaf = numbered_leaf("", &slug(stem), n, &format!(".{extension}"));
                format!("{media}/{leaf}")
            })
            .find(|path| taken.insert(path.clone()))
            .unwrap();
        files.push(StagedAsset {
            rel_path: relative.clone().into(),
            source_path,
        });
        Ok(relative)
    };
    let mut waves = BTreeMap::new();
    for sound in project.sounds.values_mut() {
        if let Some(rel) = waves.get(&sound.file) {
            sound.file = String::clone(rel);
        } else {
            let rel = stage(&sound.file, "sounds", "wav")?;
            waves.insert(std::mem::replace(&mut sound.file, rel.clone()), rel);
        }
    }
    let rigs = rig_references(project, craft.as_deref())
        .into_keys()
        .map(|rig| stage(&rig, "rigs", "nam").map(|rel| (rig, rel)))
        .collect::<Result<_>>()?;
    rewrite_rigs(project, craft, &rigs);
    Ok(files)
}
