use super::*;
use crate::theme::{self, CockpitUi, small, strong};
use eframe::egui::{self, Align, Key, Layout, Modifiers, ScrollArea, Sense, vec2};
use nada_core::{
    Frame,
    library::{
        AssetSource, Library, LibraryEntry, LibraryError, LibraryId, LibraryKind, LibraryOrigin,
        LoadMode, MetaPatch, NewEntry, SampleInput,
    },
};
use std::{collections::HashMap, fs, path::Path, time::SystemTime};

use nada_core::rigs::sacred::BOWL_PRESETS;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SoundsDrawerTab {
    #[default]
    ThisPiece,
    Library,
}

#[derive(Clone)]
pub(super) struct LibraryDrag(pub LibraryId);

pub(super) struct LibraryState {
    pub entries: Vec<LibraryEntry>,
    pub recent: Vec<LibraryEntry>,
    pub warnings: Vec<String>,
    pub dirty: bool,
    pub tab: SoundsDrawerTab,
    pub query: String,
    pub favorites_only: bool,
    pub craft_only: bool,
    pub selected: Option<LibraryId>,
    pub renaming: Option<(LibraryId, String)>,
    pub editing_notes: Option<(LibraryId, String)>,
    library: Option<Library>,
    frames: HashMap<LibraryId, Arc<[Frame]>>,
    recent_frames: HashMap<LibraryId, Arc<[Frame]>>,
    pub(super) preset_job: Option<(usize, creative_preview::SketchJob)>,
    focus: Option<egui::Id>,
    delete: Option<LibraryId>,
    load_into_lab: bool,
    #[cfg(test)]
    test_root: PathBuf,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            recent: Vec::new(),
            warnings: Vec::new(),
            dirty: true,
            tab: SoundsDrawerTab::default(),
            query: String::new(),
            favorites_only: false,
            craft_only: false,
            selected: None,
            renaming: None,
            editing_notes: None,
            library: None,
            frames: HashMap::new(),
            recent_frames: HashMap::new(),
            preset_job: None,
            focus: None,
            delete: None,
            load_into_lab: false,
            #[cfg(test)]
            test_root: std::env::temp_dir()
                .join(format!("nada-library-ui-{}", crate::vibes::fresh_salt())),
        }
    }
}

#[cfg(test)]
impl Drop for LibraryState {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.test_root);
    }
}

impl LibraryState {
    pub fn open(&mut self) -> Result<Library, LibraryError> {
        if let Some(library) = &self.library {
            return Ok(library.clone());
        }
        #[cfg(not(test))]
        let library = Library::open_default()?;
        #[cfg(test)]
        let library = Library::open(&self.test_root)?;
        self.library = Some(library.clone());
        Ok(library)
    }

    pub(super) fn browsing_for_lab(&self) -> bool {
        self.load_into_lab
    }

    pub(super) fn clear_lab_context(&mut self) {
        self.load_into_lab = false;
        self.craft_only = false;
    }

    pub fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.warnings.clear();
        let result = self
            .open()
            .map_err(|error| error.to_string())
            .and_then(|library| {
                Ok((
                    scan_catalog(library.root(), false)?,
                    scan_catalog(&library.root().join(".recent"), true)?,
                ))
            });
        match result {
            Ok(((entries, warnings), (recent, recent_warnings))) => {
                self.frames
                    .retain(|id, _| entries.iter().any(|entry| &entry.id == id));
                self.recent_frames
                    .retain(|id, _| recent.iter().any(|entry| &entry.id == id));
                self.entries = entries;
                self.recent = recent;
                self.warnings
                    .extend(warnings.into_iter().chain(recent_warnings));
            }
            Err(error) => {
                self.library = None;
                self.warnings.push(error);
            }
        }
    }

    fn visible(&self) -> impl Iterator<Item = &LibraryEntry> {
        let query = self.query.to_lowercase();
        self.entries.iter().filter(move |entry| {
            if (self.favorites_only && !entry.favorite)
                || (self.craft_only && entry.craft.is_none())
            {
                return false;
            }
            let searchable =
                format!("{} {} {}", entry.name, origin_line(entry), entry.notes).to_lowercase();
            query
                .split_whitespace()
                .all(|word| searchable.contains(word))
        })
    }
}

// The engine's list() validates WAV headers. Browse metadata here, then let
// the engine validate the bundle when it is played, applied or edited.
fn scan_catalog(dir: &Path, recent: bool) -> Result<(Vec<LibraryEntry>, Vec<String>), String> {
    if !fs::symlink_metadata(dir)
        .map_err(|error| error.to_string())?
        .is_dir()
    {
        return Err(format!("Ongeldige bibliotheekmap: {}", dir.display()));
    }
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    for child in fs::read_dir(dir).map_err(|error| error.to_string())? {
        let child = match child {
            Ok(child) => child,
            Err(error) => {
                warnings.push(error.to_string());
                continue;
            }
        };
        if child.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        match catalog_entry(&child, recent) {
            Ok(entry) => entries.push(entry),
            Err(error) if child.path().exists() => {
                warnings.push(format!("{}: {error}", child.path().display()))
            }
            Err(_) => (),
        }
    }
    entries.sort_by(|(a, a_time), (b, b_time)| {
        (if recent {
            std::cmp::Ordering::Equal
        } else {
            b.favorite.cmp(&a.favorite)
        })
        .then_with(|| b.created_unix.cmp(&a.created_unix))
        .then_with(|| b_time.cmp(a_time))
        .then_with(|| a.id.cmp(&b.id))
    });
    Ok((
        entries.into_iter().map(|(entry, _)| entry).collect(),
        warnings,
    ))
}

fn catalog_entry(
    child: &fs::DirEntry,
    recent: bool,
) -> Result<(LibraryEntry, Option<SystemTime>), String> {
    let id: LibraryId = child
        .file_name()
        .to_string_lossy()
        .parse::<LibraryId>()
        .map_err(|error| error.to_string())?;
    if !child
        .file_type()
        .map_err(|error| error.to_string())?
        .is_dir()
    {
        return Err("Verwacht een map met een bewaarde klank.".into());
    }
    let dir = child.path();
    let backup = dir.join(".recent-entry.toml");
    let path = if recent && fs::symlink_metadata(&backup).is_ok() {
        backup
    } else {
        dir.join("entry.toml")
    };
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("Ongeldig kaartbestand.".into());
    }
    let text = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let entry: LibraryEntry = toml::from_str(&text).map_err(|error| error.to_string())?;
    if entry.schema_version != 1
        || entry.id != id
        || entry.name.trim().is_empty()
        || !entry.duration_s.is_finite()
        || entry.duration_s < 0.
        || !(entry.peaks.len() == 256 || entry.peaks.is_empty())
        || (recent && entry.kind != LibraryKind::Creation)
    {
        return Err("Ongeldige klankkaart.".into());
    }
    let modified = if recent {
        metadata.modified().ok()
    } else {
        None
    };
    Ok((entry, modified))
}

pub(super) fn named_entry(
    origin: LibraryOrigin,
    detail: &str,
    name: &str,
    key: Option<&str>,
) -> NewEntry {
    let name = if name.trim().is_empty() {
        "Klank"
    } else {
        name.trim()
    };
    NewEntry {
        name: match key.filter(|key| !key.is_empty()) {
            Some(key) => format!("{name} in {}", crate::display_nl::key_label_nl(key)),
            None => name.into(),
        },
        origin,
        detail: detail.into(),
        favorite: true,
        ..Default::default()
    }
}

fn origin_line(entry: &LibraryEntry) -> String {
    let origin = match entry.origin {
        LibraryOrigin::Kweek => "Kweek",
        LibraryOrigin::Klanklab => "Klanklab",
        LibraryOrigin::Studio => "Studio",
        LibraryOrigin::Opname => "Opname",
        LibraryOrigin::Paint => "Paint",
        LibraryOrigin::Agent => "Agent Nada",
    };
    let mut line = format!("uit {origin}");
    if entry.kind == LibraryKind::Sample {
        line.push_str(&format!(" · {:.1} s", entry.duration_s).replace('.', ","));
    } else {
        let detail = (!entry.detail.is_empty())
            .then_some(entry.detail.as_str())
            .or(entry.engine.as_deref());
        if let Some(detail) = detail {
            line.push_str(" · ");
            line.push_str(detail);
        }
        if let Some(key) = &entry.key {
            line.push_str(" · ");
            line.push_str(&crate::display_nl::key_label_nl(key));
        }
    }
    line
}

#[cfg(not(test))]
fn open_in_file_manager(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
fn open_in_file_manager(_: &Path) -> std::io::Result<()> {
    Ok(())
}

impl Studio {
    pub(super) fn set_sounds_drawer(&mut self, open: bool) {
        if open && !self.sounds_open {
            self.library.frames.clear();
            self.library.recent_frames.clear();
        }
        self.sounds_open = open;
        self.library.dirty |= open;
        if open {
            self.agent_nada.open = false;
            self.agent_nada.focus = false;
        } else {
            self.release_audition(&AuditionOwner::SoundLibrary);
        }
    }

    pub(super) fn open_library_drawer(&mut self, lab: bool) {
        self.library.tab = SoundsDrawerTab::Library;
        self.library.craft_only = lab;
        self.library.load_into_lab = lab;
        if lab {
            self.library.query.clear();
        }
        self.set_sounds_drawer(true);
    }

    pub(super) fn toggle_sounds_drawer(&mut self) {
        if self.doc.is_none() {
            self.library.tab = SoundsDrawerTab::Library;
        }
        self.set_sounds_drawer(!self.sounds_open);
    }

    pub(super) fn library_for_project_sounds(&mut self) {
        self.library.tab = SoundsDrawerTab::ThisPiece;
        self.library.craft_only = false;
        self.library.load_into_lab = false;
        self.set_sounds_drawer(true);
    }

    pub(super) fn library_saved(&mut self, result: Result<LibraryEntry, LibraryError>) {
        match result {
            Ok(_) => {
                self.library.dirty = true;
                self.notice("Bewaard in Bibliotheek");
            }
            Err(error) => self.error(format!("Bewaren in Bibliotheek lukt niet. {error}")),
        }
    }

    pub(super) fn save_library_track(&mut self, doc: &Document, track: &str) {
        let selected = self
            .clips_selected
            .iter()
            .filter(|(name, _)| name == track)
            .filter_map(|(_, index)| doc.project.tracks.get(track)?.clips.get(*index))
            .map(crate::model::clip_range)
            .fold(None, |range: Option<(f64, f64)>, (start, length)| {
                let (lo, hi) = range.unwrap_or((start, start + length));
                Some((lo.min(start), hi.max(start + length)))
            });
        let range = if self.looping {
            Some((self.loop_range.start, self.loop_range.end))
        } else {
            selected
        };
        let result = self.library.open().and_then(|library| {
            library.save_creation(
                named_entry(LibraryOrigin::Studio, "Spoor", track, None),
                &doc.project,
                &[track.into()],
                range,
                None,
                AssetSource::from_project(&doc.dir),
                None,
            )
        });
        self.library_saved(result);
    }

    pub(super) fn save_library_sample(&mut self, doc: &Document, name: &str) {
        let Some(sound) = doc.project.sounds.get(name) else {
            return;
        };
        let result = self.library.open().and_then(|library| {
            library.save_sample(
                named_entry(LibraryOrigin::Opname, "", name, None),
                SampleInput::File(&doc.dir.join(&sound.file)),
                sound,
            )
        });
        self.library_saved(result);
    }

    pub(super) fn library_playing(&self, id: &LibraryId, recent: bool) -> bool {
        self.audition
            .sound_name()
            .is_some_and(|name| name == audition_name(id, recent))
    }

    pub(super) fn play_library_entry(&mut self, id: &LibraryId, recent: bool) {
        self.library.preset_job = None;
        if self.library_playing(id, recent) {
            self.release_audition(&AuditionOwner::SoundLibrary);
            return;
        }
        if self.voice_mic.busy() || self.audio_capture.is_some() || self.take.is_some() {
            self.notice("Stop de opname om de klank te beluisteren.");
            return;
        }
        let result = self.library.open().and_then(|library| {
            let cache = if recent {
                &mut self.library.recent_frames
            } else {
                &mut self.library.frames
            };
            if let Some(frames) = cache.get(id) {
                return Ok(frames.clone());
            }
            let frames = if recent {
                library.load_recent_preview_frames(id)?
            } else {
                library.load_preview_frames(id)?
            };
            cache.insert(id.clone(), frames.clone());
            Ok(frames)
        });
        match result {
            Ok(frames) => {
                if self.running {
                    self.set_transport(false);
                }
                self.audition_library(&audition_name(id, recent), frames);
            }
            Err(error) => self.error(format!("Beluisteren lukt niet. {error}")),
        }
    }

    pub(super) fn promote_library_recent(
        &mut self,
        id: &LibraryId,
    ) -> Result<LibraryEntry, LibraryError> {
        let entry = self.library.open()?.promote_recent(id, None)?;
        if self.library_playing(id, true) {
            self.release_audition(&AuditionOwner::SoundLibrary);
        }
        Ok(entry)
    }

    pub(super) fn library_track_drop(&mut self, response: &egui::Response, track: &str) {
        if response.dnd_hover_payload::<LibraryDrag>().is_some() {
            theme::paint_neon_halo(
                &response.ctx.layer_painter(response.layer_id),
                response.rect.shrink(1.),
                3.,
                false,
                true,
            );
        }
        if let Some(payload) = response.dnd_release_payload::<LibraryDrag>() {
            self.drop_library_entry(&payload.0, Some(track));
        }
    }

    pub(super) fn drop_library_entry(&mut self, id: &LibraryId, track: Option<&str>) {
        self.library.refresh();
        let Some(entry) = self.library.entries.iter().find(|entry| &entry.id == id) else {
            return;
        };
        let mode = match (entry.kind, track) {
            (LibraryKind::Creation, Some(track)) => LoadMode::ReplaceTrackSound {
                track_name: track.into(),
            },
            (LibraryKind::Creation, None) => LoadMode::AddTracks,
            (LibraryKind::Sample, None) => LoadMode::ImportSample,
            (LibraryKind::Sample, Some(_)) => {
                self.notice("Sleep deze opname naar een lege plek in de tijdlijn.");
                return;
            }
        };
        if let Err(error) = self.stage_library_import(id, mode) {
            self.error(error);
        }
    }

    fn stage_library_import(&mut self, id: &LibraryId, mode: LoadMode) -> Result<(), String> {
        if self.pending || self.is_recording_any() {
            return Err("Wacht tot je opname of wijziging is bewaard.".into());
        }
        if self.live_agent_draft.is_some() {
            return Err("Stop Agent Nada om een bibliotheekklank toe te voegen.".into());
        }
        if self.pending_change.is_some() {
            return Err("Rond de huidige proef af voordat je een volgende klank toevoegt.".into());
        }
        let doc = self.doc.clone().ok_or("Open eerst een stuk.")?;
        let library = self.library.open().map_err(|error| error.to_string())?;
        let mut prepared = library
            .apply(id, &doc.project, Some(&doc.dir), mode)
            .map_err(|error| error.to_string())?;
        if prepared.imported_sound.is_some() && prepared.added_tracks.is_empty() {
            let (entry, _) = library.get(id).map_err(|error| error.to_string())?;
            add_sample_track(&entry, &mut prepared, self.cue);
        }
        let proposed_text = prepared.project.to_text()?;
        let original_text = doc.text.clone();
        let generated_files = prepared
            .materialize_into(&doc.dir)
            .map_err(|error| error.to_string())?;
        let diff = nada_agent::ProjectDiff::between(&original_text, &proposed_text);
        self.pending_change = Some(Box::new(PendingChange {
            dir: doc.dir.clone(),
            original_text,
            proposed_text,
            generated_files,
            diff,
            wrote_full_project: false,
        }));
        self.keep_conflict = None;
        self.hear_change(true);
        self.notice("Bibliotheekklank klaar om te proberen");
        Ok(())
    }
}

fn audition_name(id: &LibraryId, recent: bool) -> String {
    format!("library/{}{id}", if recent { "recent/" } else { "" })
}

pub(super) fn add_sample_track(
    entry: &LibraryEntry,
    prepared: &mut nada_core::library::PreparedImport,
    cue: f64,
) {
    let Some(sound) = prepared.imported_sound.clone() else {
        return;
    };
    if entry.duration_s <= 0. {
        return;
    }
    let project = &mut prepared.project;
    let track = crate::model::add_track(project, sound.trim_start_matches("n-"), None);
    project
        .tracks
        .get_mut(&track)
        .unwrap()
        .clips
        .push(nada_core::project::Clip::Audio(
            nada_core::project::AudioClip {
                sound,
                start_beats: cue,
                length_beats: entry.duration_s * project.tempo_bpm / 60.,
                ..Default::default()
            },
        ));
    prepared.primary_track = Some(track.clone());
    prepared.added_tracks.push(track);
}

#[derive(Clone, Copy)]
enum CardAction {
    Play,
    Favorite,
    Rename,
    Notes,
    ShowFolder,
    Delete,
    Add,
    Replace,
    Open,
    Seed,
    Craft,
}

impl Studio {
    pub(super) fn library_keyboard(&mut self, ctx: &Context) -> bool {
        if !self.library_focus(ctx) || ctx.text_edit_focused() || ctx.any_popup_open() {
            return false;
        }
        let key = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let step = i32::from(key(Key::ArrowDown)) - i32::from(key(Key::ArrowUp));
        if step != 0 {
            // egui queues spatial navigation before the app sees these keys.
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            let ids: Vec<_> = self
                .library
                .visible()
                .map(|entry| entry.id.clone())
                .collect();
            if !ids.is_empty() {
                let selected = ids
                    .iter()
                    .position(|id| Some(id) == self.library.selected.as_ref());
                let index = selected.map_or(0, |index| {
                    (index as i32 + step).clamp(0, ids.len() as i32 - 1) as usize
                });
                self.library.selected = Some(ids[index].clone());
                if let Some(old) = self.library.focus.take() {
                    ctx.memory_mut(|memory| memory.surrender_focus(old));
                }
            }
        }
        if key(Key::Space)
            && let Some(id) = self.library.selected.clone()
        {
            self.play_library_entry(&id, false);
        }
        true
    }

    pub(super) fn library_focus(&self, ctx: &Context) -> bool {
        self.sounds_open
            && self.library.tab == SoundsDrawerTab::Library
            && self
                .library
                .focus
                .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)))
    }

    pub(super) fn library_drawer_contents(&mut self, ui: &mut Ui) {
        self.library.refresh();
        ui.spacing_mut().item_spacing = vec2(5., 5.);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.library.query)
                    .hint_text("Zoek in bibliotheek...")
                    .desired_width((ui.available_width() - 37.).max(40.)),
            );
            let filter = self.library.favorites_only;
            if crate::glyphs::library_star(ui, filter, "Alleen favorieten").clicked() {
                self.library.favorites_only = !filter;
            }
        });
        if self.library.craft_only && ui.small_keycap("Alleen Klanklab ×").clicked() {
            self.library.craft_only = false;
        }
        if !self.library.warnings.is_empty() {
            ui.label(small("Een deel van de bibliotheek is niet leesbaar."))
                .on_hover_text(self.library.warnings.join("\n"));
        }
        self.poll_bowl_preset();
        let entries: Vec<_> = self.library.visible().cloned().collect();
        let query = self.library.query.to_lowercase();
        let presets = BOWL_PRESETS
            .iter()
            .enumerate()
            .filter(|(_, preset)| {
                !self.library.favorites_only
                    && query
                        .split_whitespace()
                        .all(|word| preset.name.to_lowercase().contains(word))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if entries.is_empty() && presets.is_empty() {
            ui.label(small("Geen klanken gevonden."));
        }
        ScrollArea::vertical()
            .id_salt("personal_library_cards")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in &entries {
                    ui.push_id(entry.id.as_str(), |ui| self.library_card(ui, entry));
                }
                for index in presets {
                    ui.push_id(("bowl preset", index), |ui| {
                        self.bowl_preset_card(ui, index)
                    });
                }
            });
    }

    fn poll_bowl_preset(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some((index, job)) = &self.library.preset_job else {
            return;
        };
        let index = *index;
        match job.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(frames)) => self.audition_library(BOWL_PRESETS[index].name, frames),
            Ok(Err(err)) => self.error(err),
            Err(TryRecvError::Disconnected) => {
                self.error("Het beluisteren van deze klank is onderbroken.")
            }
        }
        self.library.preset_job = None;
    }

    fn bowl_preset_card(&mut self, ui: &mut Ui, index: usize) {
        let preset = &BOWL_PRESETS[index];
        let playing = self.audition.sound_name() == Some(preset.name)
            || self
                .library
                .preset_job
                .as_ref()
                .is_some_and(|(i, _)| *i == index);
        theme::library_plate(ui, vec2(ui.available_width(), 60.), playing, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.horizontal(|ui| {
                let play = crate::glyphs::library_play(ui, playing, preset.name);
                if play.clicked() {
                    if playing {
                        self.release_audition(&AuditionOwner::SoundLibrary);
                    } else if self.is_recording_any() {
                        self.notice("Stop de opname om de klank te beluisteren.");
                    } else {
                        if self.running {
                            self.set_transport(false);
                        }
                        self.stop_all_auditions();
                        self.claim_audition(AuditionOwner::SoundLibrary);
                        self.library.preset_job = Some((
                            index,
                            creative_preview::audition_render(
                                ui.ctx(),
                                None,
                                preset.preview(),
                                false,
                            ),
                        ));
                    }
                }
                ui.add(egui::Label::new(strong(preset.name, 14.)).truncate())
                    .on_hover_text(preset.gesture);
            });
            ui.horizontal(|ui| {
                ui.add_space(34.);
                ui.keycap_menu("Detail", |ui| {
                    ui.set_max_width(240.);
                    ui.label(preset.gesture);
                    ui.label(small(preset.source));
                });
                if self.tutorial_goal() == Some(crate::StepGoal::LibrarySound)
                    && ui.small_keycap("Op spoor").clicked()
                    && let (Some(doc), Some(crate::Channel::Track(name))) =
                        (self.doc.clone(), self.track.clone())
                {
                    let source = preset.preview();
                    if let Some(body) = source.tracks.values().find_map(|t| t.instrument.clone()) {
                        let mut project = doc.project.clone();
                        if let Some(track) = project.tracks.get_mut(&name) {
                            track.instrument = Some(body);
                            self.edit(&doc, project);
                            self.set_sounds_drawer(false);
                        }
                    }
                }
                if self.doc.is_some() && ui.small_keycap("Klanklab").clicked() {
                    self.load_sacred_preset(preset.spec());
                }
            });
        });
    }

    fn library_card(&mut self, ui: &mut Ui, entry: &LibraryEntry) {
        let playing = self.library_playing(&entry.id, false);
        let selected = self.library.selected.as_ref() == Some(&entry.id);
        let playhead = playing
            .then(|| {
                self.audition
                    .started()
                    .zip(self.audition.deadline())
                    .map(|(start, end)| start.elapsed().as_secs_f32() / (end - start).as_secs_f32())
            })
            .flatten();
        let mut action = None;
        let mut patch = None;
        let mut focus = None;
        let mut play_response = None;
        let deleting = self.library.delete.as_ref() == Some(&entry.id);
        let width = ui.available_width();
        theme::library_plate(ui, vec2(width, 72.), playing, |ui| {
            ui.spacing_mut().item_spacing = vec2(4., 1.);
            ui.spacing_mut().interact_size.y = 15.;
            let can_drag = self.main_mode == MainMode::Studio && self.doc.is_some();
            if can_drag {
                ui.interact(
                    ui.max_rect(),
                    ui.make_persistent_id("library card drag"),
                    Sense::drag(),
                )
                .dnd_set_drag_payload(LibraryDrag(entry.id.clone()));
            }
            ui.horizontal(|ui| {
                let play = crate::glyphs::library_play(ui, playing, &entry.name);
                if play.clicked() {
                    action = Some(CardAction::Play);
                }
                play_response = Some(play);
                let editing = self
                    .library
                    .renaming
                    .as_mut()
                    .filter(|(id, _)| id == &entry.id);
                let name_width = (ui.available_width() - 62.).max(36.);
                ui.allocate_ui_with_layout(
                    vec2(name_width, 23.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(name_width);
                        if let Some((_, name)) = editing {
                            if let Some(value) = inline_edit(ui, "Naam", name) {
                                patch = value.map(|name| MetaPatch {
                                    name: Some(name),
                                    ..Default::default()
                                });
                                focus = Some("Naam");
                            }
                        } else {
                            let name = ui
                                .add(
                                    egui::Label::new(strong(&entry.name, 14.))
                                        .sense(Sense::click_and_drag())
                                        .wrap(),
                                )
                                .on_hover_text(&entry.name);
                            if can_drag {
                                name.dnd_set_drag_payload(LibraryDrag(entry.id.clone()));
                            }
                            if name.clicked() {
                                self.library.selected = Some(entry.id.clone());
                                if let Some(play) = &play_response {
                                    play.request_focus();
                                    self.library.focus = Some(play.id);
                                }
                            }
                        }
                    },
                );
                if crate::glyphs::library_star(
                    ui,
                    entry.favorite,
                    if entry.favorite {
                        "Verwijder uit favorieten"
                    } else {
                        "Maak favoriet"
                    },
                )
                .clicked()
                {
                    action = Some(CardAction::Favorite);
                }
                ui.keycap_menu("···", |ui| {
                    for (label, choice) in [
                        ("Hernoem", CardAction::Rename),
                        ("Notitie", CardAction::Notes),
                        ("Toon map", CardAction::ShowFolder),
                        ("Verwijder", CardAction::Delete),
                    ] {
                        if ui.small_keycap(label).clicked() {
                            action = Some(choice);
                            ui.close();
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add_space(36.);
                ui.add(egui::Label::new(small(origin_line(entry))).truncate());
            });
            ui.horizontal(|ui| {
                if deleting {
                    ui.label(small("Klank verwijderen?"));
                    if ui.small_keycap("Ja").clicked() {
                        action = Some(CardAction::Delete);
                    }
                    if ui.small_keycap("Annuleer").clicked() {
                        self.library.delete = None;
                    }
                } else if let Some((_, notes)) = self
                    .library
                    .editing_notes
                    .as_mut()
                    .filter(|(id, _)| id == &entry.id)
                {
                    if let Some(value) = inline_edit(ui, "Notitie", notes) {
                        patch = value.map(|notes| MetaPatch {
                            notes: Some(notes),
                            ..Default::default()
                        });
                        focus = Some("Notitie");
                    }
                } else {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().button_padding.x = 6.;
                        let mut button = |label, choice| {
                            if ui.small_keycap(small(label).color(theme::BONE)).clicked() {
                                action = Some(choice);
                            }
                        };
                        if self.library.load_into_lab && self.sound_lab.is_open() {
                            if entry.kind == LibraryKind::Creation {
                                button("Laad in Klanklab", CardAction::Craft);
                            }
                        } else if self.on_start() {
                            button("Open als nieuw stuk", CardAction::Open);
                        } else if self.main_mode == MainMode::Kweek {
                            if self.doc.is_some() {
                                button("Voeg toe", CardAction::Add);
                            }
                            button("Kweekbron", CardAction::Seed);
                        } else {
                            if entry.kind == LibraryKind::Creation
                                && matches!(self.track, Some(Channel::Track(_)))
                            {
                                button("Op spoor", CardAction::Replace);
                            }
                            button("Voeg toe", CardAction::Add);
                        }
                        let scope = theme::library_scope(ui, &entry.peaks, playhead);
                        if can_drag {
                            scope.dnd_set_drag_payload(LibraryDrag(entry.id.clone()));
                        }
                    });
                }
            });
        });
        if let Some(play) = play_response {
            if selected
                && self.library.focus.is_none()
                && self.library.renaming.is_none()
                && self.library.editing_notes.is_none()
            {
                play.request_focus();
                play.scroll_to_me_animation(
                    Some(Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
                self.library.focus = Some(play.id);
            } else if play.has_focus() || play.clicked() {
                self.library.selected = Some(entry.id.clone());
                self.library.focus = Some(play.id);
            }
        }
        if focus == Some("Naam") {
            self.library.renaming = None;
        }
        if focus == Some("Notitie") {
            self.library.editing_notes = None;
        }
        if let Some(patch) = patch {
            self.library_patch(&entry.id, patch);
        }
        if let Some(action) = action {
            self.library_card_action(entry, action);
        }
    }

    fn library_patch(&mut self, id: &LibraryId, patch: MetaPatch) {
        match self
            .library
            .open()
            .and_then(|library| library.patch(id, patch))
        {
            Ok(_) => self.library.dirty = true,
            Err(error) => self.error(format!("Aanpassen lukt niet. {error}")),
        }
    }

    fn library_card_action(&mut self, entry: &LibraryEntry, action: CardAction) {
        let id = &entry.id;
        match action {
            CardAction::Play => self.play_library_entry(id, false),
            CardAction::Favorite => self.library_patch(
                id,
                MetaPatch {
                    favorite: Some(!entry.favorite),
                    ..Default::default()
                },
            ),
            CardAction::Rename => self.library.renaming = Some((id.clone(), entry.name.clone())),
            CardAction::Notes => {
                self.library.editing_notes = Some((id.clone(), entry.notes.clone()))
            }
            CardAction::ShowFolder => {
                let result = self
                    .library
                    .open()
                    .map_err(|error| error.to_string())
                    .and_then(|library| {
                        library.get(id).map_err(|error| error.to_string())?;
                        open_in_file_manager(&library.root().join(id.as_str()))
                            .map_err(|error| error.to_string())
                    });
                if let Err(error) = result {
                    self.error(format!("Map openen lukt niet. {error}"));
                }
            }
            CardAction::Delete if self.library.delete.as_ref() != Some(id) => {
                self.library.delete = Some(id.clone())
            }
            CardAction::Delete => {
                match self.library.open().and_then(|library| library.delete(id)) {
                    Ok(()) => {
                        if self.library_playing(id, false) {
                            self.release_audition(&AuditionOwner::SoundLibrary);
                        }
                        self.library.delete = None;
                        self.library.dirty = true;
                    }
                    Err(error) => self.error(format!("Verwijderen lukt niet. {error}")),
                }
            }
            CardAction::Add => self.drop_library_entry(id, None),
            CardAction::Replace => {
                if let Some(Channel::Track(track)) = self.track.clone() {
                    self.drop_library_entry(id, Some(&track));
                }
            }
            CardAction::Open => self.open_library_piece(entry),
            CardAction::Seed => self.use_library_kweek(entry, false),
            CardAction::Craft => self.load_library_craft(id),
        }
    }

    fn open_library_piece(&mut self, entry: &LibraryEntry) {
        if self.pending {
            return;
        }
        let result = self.library.open().and_then(|library| {
            library.apply(&entry.id, &Project::default(), None, LoadMode::NewProject)
        });
        match result {
            Ok(mut prepared) => {
                add_sample_track(entry, &mut prepared, 0.);
                self.stop_all_auditions();
                self.pending = true;
                self.send(Command::NewLibrary(
                    Box::new(prepared),
                    LaunchMode::StoryStudio,
                ));
            }
            Err(error) => self.error(format!("Stuk openen lukt niet. {error}")),
        }
    }
}

fn inline_edit(ui: &mut Ui, label: &str, value: &mut String) -> Option<Option<String>> {
    let id = ui.make_persistent_id(label);
    let edit = ui.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .hint_text(label)
            .desired_width(ui.available_width()),
    );
    let first = ui.data_mut(|data| {
        !data
            .remove_temp::<bool>(id.with("editing"))
            .unwrap_or(false)
    });
    if first {
        edit.request_focus();
    } else if ui.input(|input| input.key_pressed(Key::Escape)) {
        return Some(None);
    } else if edit.lost_focus() || ui.input(|input| input.key_pressed(Key::Enter)) {
        return Some(Some(value.trim().to_owned()));
    }
    ui.data_mut(|data| data.insert_temp(id.with("editing"), true));
    None
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rects};
    use nada_core::{
        Session,
        library::LibraryFilter,
        project::Sound,
        rigs::{CraftEngine, SoundCraftSpec, build_crafted_track},
    };

    pub(crate) fn ui() -> TestUi {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.info_view = false;
        ui
    }

    pub(crate) fn click(ui: &mut TestUi, label: &str, x: std::ops::Range<f32>) {
        let frame = ui.draw(vec![]);
        let point = text_rects(&frame, label)
            .into_iter()
            .map(|rect| rect.center())
            .find(|at| x.contains(&at.x) && (0. ..ui.size.y).contains(&at.y))
            .unwrap_or_else(|| panic!("expected {label:?} in {x:?}"));
        ui.click(point);
    }

    pub(crate) fn star_rects(frame: &egui::FullOutput) -> Vec<egui::Rect> {
        fn scan(shape: &egui::Shape, stars: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Mesh(mesh)
                    if mesh.vertices.len() == 11
                        && mesh.indices.len() == 30
                        && mesh.indices[..6] == [0, 1, 2, 0, 2, 3] =>
                {
                    stars.push(egui::Rect::from_points(
                        &mesh
                            .vertices
                            .iter()
                            .map(|vertex| vertex.pos)
                            .collect::<Vec<_>>(),
                    ));
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| scan(shape, stars)),
                _ => (),
            }
        }
        let mut stars = Vec::new();
        for clipped in &frame.shapes {
            scan(&clipped.shape, &mut stars);
        }
        stars
    }

    pub(crate) fn click_star(ui: &mut TestUi, range: egui::Rect) {
        let frame = ui.draw(vec![]);
        let point = star_rects(&frame)
            .into_iter()
            .map(|rect| rect.center())
            .find(|point| range.contains(*point))
            .unwrap_or_else(|| panic!("expected a star in {range:?}"));
        ui.click(point);
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    pub(crate) fn fixture_project() -> Project {
        let mut project = Project {
            key: "D dorian".into(),
            tempo_bpm: 104.,
            ..Project::default()
        };
        build_crafted_track(
            &mut project,
            &SoundCraftSpec {
                engine: CraftEngine::Chimera,
                role_name: Some("Glazen bas".into()),
                ..Default::default()
            },
        );
        project
    }

    pub(crate) fn document(ui: &mut TestUi, project: &Project) -> Arc<Document> {
        let library = ui.studio.library.open().unwrap();
        let dir = library
            .root()
            .join(format!(".test-piece-{}", crate::vibes::fresh_salt()));
        let text = project.to_text().unwrap();
        nada_core::new_project_from_text(&dir, &text).unwrap();
        let session = Session::from_text(&dir, &text).unwrap();
        let doc = Arc::new(Document::new(dir, text, &session));
        ui.studio.saved = Some(doc.clone());
        ui.studio.doc = Some(doc.clone());
        ui.studio.track = doc.project.order.first().cloned().map(Channel::Track);
        doc
    }

    pub(crate) fn creation(ui: &mut TestUi, name: &str, favorite: bool) -> LibraryEntry {
        let project = fixture_project();
        let mut new = named_entry(LibraryOrigin::Kweek, "Tegenspel", name, None);
        new.favorite = favorite;
        let entry = ui
            .studio
            .library
            .open()
            .unwrap()
            .save_creation(
                new,
                &project,
                &project.order,
                None,
                None,
                AssetSource::default(),
                None,
            )
            .unwrap();
        ui.studio.library.dirty = true;
        entry
    }

    #[test]
    fn library_drawer_search_favorites_keyboard_play_and_inline_rename() {
        let mut ui = ui();
        let first = creation(&mut ui, "Glas en adem", true);
        let second = creation(&mut ui, "Houten aanslag", false);
        click(&mut ui, "Bibliotheek", 0. ..1000.);
        let right = 992. ..1280.;
        let frame = ui.draw(vec![]);
        let search = text_rects(&frame, "Zoek in bibliotheek...")[0].center();
        ui.click(search);
        ui.draw(vec![egui::Event::Text("houten".into())]);
        assert_eq!(
            ui.studio
                .library
                .visible()
                .map(|entry| &entry.id)
                .collect::<Vec<_>>(),
            vec![&second.id]
        );
        ui.draw(vec![
            key(Key::A, Modifiers::COMMAND),
            key(Key::Backspace, Modifiers::NONE),
        ]);
        let filter = star_rects(&ui.draw(vec![]))
            .into_iter()
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap()
            .center();
        ui.click(filter);
        assert_eq!(
            ui.studio
                .library
                .visible()
                .map(|entry| &entry.id)
                .collect::<Vec<_>>(),
            vec![&first.id]
        );
        ui.click(filter);
        let name = text_rects(&ui.draw(vec![]), "Glas en adem")[0].center();
        ui.draw(vec![egui::Event::PointerMoved(name)]);
        assert!(ui.studio.audition.owner().is_none());
        assert!(ui.studio.library.frames.is_empty());
        ui.click(name);
        ui.draw(vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(ui.studio.library.selected.as_ref(), Some(&second.id));
        ui.draw(vec![key(Key::Space, Modifiers::NONE)]);
        assert!(ui.studio.library_playing(&second.id, false));
        assert!(ui.studio.library.frames.contains_key(&second.id));
        assert!(ui.audio.try_iter().any(|command| matches!(command, AudioCommand::Audition(Some(frames)) if frames.iter().flatten().any(|sample| sample.abs() > 0.01))));
        ui.draw(vec![key(Key::Space, Modifiers::NONE)]);
        assert!(!ui.studio.library_playing(&second.id, false));

        click(&mut ui, "···", right.clone());
        click(&mut ui, "Hernoem", right);
        ui.draw(vec![]);
        ui.draw(vec![
            key(Key::A, Modifiers::COMMAND),
            egui::Event::Text("Glazen tegenstem".into()),
        ]);
        ui.draw(vec![key(Key::Enter, Modifiers::NONE)]);
        let library = ui.studio.library.open().unwrap();
        assert_eq!(library.get(&first.id).unwrap().0.name, "Glazen tegenstem");
    }

    #[test]
    fn cards_use_stored_peaks_even_when_the_preview_wav_cannot_be_opened() {
        let mut ui = ui();
        let entry = creation(&mut ui, "Glas en adem", true);
        let library = ui.studio.library.open().unwrap();
        fs::write(
            library.root().join(entry.id.as_str()).join("preview.wav"),
            b"corrupt",
        )
        .unwrap();
        ui.studio.open_library_drawer(false);
        let frame = ui.draw(vec![]);
        assert!(!text_rects(&frame, &entry.name).is_empty());
        assert_eq!(ui.studio.library.entries[0].peaks, entry.peaks);
        assert!(ui.studio.library.frames.is_empty());
        ui.studio.play_library_entry(&entry.id, false);
        assert!(ui.studio.fault);
        assert!(!ui.studio.library_playing(&entry.id, false));
    }

    #[test]
    fn studio_voeg_toe_creates_an_undoable_proef_and_op_spoor_keeps_clips() {
        let mut ui = ui();
        let entry = creation(&mut ui, "Glazen tegenstem", true);
        let mut project = Project::default();
        let name = crate::model::add_track(
            &mut project,
            "Eigen-motief",
            Some(crate::model::device("synth", &Default::default())),
        );
        project.tracks.get_mut(&name).unwrap().clips =
            fixture_project().tracks.into_values().next().unwrap().clips;
        let doc = document(&mut ui, &project);
        let mut worker = project_io::Worker::for_test(ui.studio.audio.clone());
        worker.run(Command::Open(doc.dir.clone()), &|_| {}).unwrap();
        ui.studio.open_library_drawer(false);
        click(&mut ui, "Voeg toe", 992. ..1280.);
        let draft = ui.studio.pending_change.as_ref().unwrap();
        assert_eq!(
            std::fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
            draft.original_text
        );
        let proposed = Project::parse(&draft.proposed_text).unwrap();
        assert_eq!(proposed.tracks.len(), 2);
        assert!(ui.studio.hear_after);
        click(&mut ui, "Mijn stuk", 0. ..500.);
        assert!(!ui.studio.hear_after);
        click(&mut ui, "Zet in mijn stuk", 0. ..600.);
        assert!(ui.studio.pending_change.is_none());
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, proposed);
        let refresh = ui
            .commands
            .try_iter()
            .find(|command| matches!(command, Command::Refresh))
            .unwrap();
        worker
            .run(refresh, &|event| ui.replies.send(event).unwrap())
            .unwrap();
        ui.studio.poll(&ui.ctx);
        click(&mut ui, "Op spoor", 992. ..1280.);
        let replacement =
            Project::parse(&ui.studio.pending_change.as_ref().unwrap().proposed_text).unwrap();
        assert_eq!(replacement.tracks[&name].clips, project.tracks[&name].clips);
        assert_eq!(
            replacement.tracks[&name].instrument.as_ref().unwrap().kind,
            "chimera"
        );
        assert_eq!(replacement.tracks.len(), 2);
        assert_eq!(ui.studio.library.entries[0].id, entry.id);
    }

    #[test]
    fn studio_drops_the_same_card_on_a_lane_rack_and_empty_timeline() {
        for (onto_track, target) in [
            (true, egui::pos2(640., 221.)),
            (true, egui::pos2(220., 520.)),
            (false, egui::pos2(640., 293.)),
        ] {
            let mut ui = ui();
            let entry = creation(&mut ui, "Glazen tegenstem", true);
            let mut project = fixture_project();
            let track = project.order[0].clone();
            project.tracks.get_mut(&track).unwrap().instrument =
                Some(crate::model::device("synth", &Default::default()));
            document(&mut ui, &project);
            ui.studio.open_library_drawer(false);
            let frame = ui.draw(vec![]);
            let source = text_rects(&frame, &entry.name)[0].center();
            let button = |at, pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            ui.draw(vec![egui::Event::PointerMoved(source)]);
            ui.draw(vec![button(source, true)]);
            ui.draw(vec![egui::Event::PointerMoved(source + vec2(-15., 0.))]);
            ui.draw(vec![egui::Event::PointerMoved(target)]);
            assert!(egui::DragAndDrop::has_payload_of_type::<LibraryDrag>(
                &ui.ctx
            ));
            ui.draw(vec![button(target, false)]);
            let draft =
                ui.studio.pending_change.as_ref().unwrap_or_else(|| {
                    panic!("expected PROEF at {target:?}: {}", ui.studio.status)
                });
            let proposed = Project::parse(&draft.proposed_text).unwrap();
            assert_eq!(proposed.tracks.len(), if onto_track { 1 } else { 2 });
            assert_eq!(proposed.tracks[&track].clips, project.tracks[&track].clips);
            assert_eq!(
                proposed.tracks[&track].instrument.as_ref().unwrap().kind,
                if onto_track { "chimera" } else { "synth" }
            );
        }
    }

    #[test]
    fn start_opens_a_saved_creation_as_an_independent_studio_piece() {
        let mut ui = ui();
        let entry = creation(&mut ui, "Dageraad", true);
        click(&mut ui, "Bibliotheek", 0. ..1000.);
        click(&mut ui, "Open als nieuw stuk", 992. ..1280.);
        let Command::NewLibrary(prepared, mode) = ui
            .commands
            .try_iter()
            .find(|command| matches!(command, Command::NewLibrary(..)))
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(mode, LaunchMode::StoryStudio);
        let library = ui.studio.library.open().unwrap();
        let dir = library.root().join(".opened-from-start");
        prepared.materialize_into(&dir).unwrap();
        let text = prepared.project.to_text().unwrap();
        nada_core::new_project_from_text(&dir, &text).unwrap();
        let session = Session::from_text(&dir, &text).unwrap();
        ui.replies
            .send(Event::Loaded(
                Arc::new(Document::new(dir, text, &session)),
                true,
                mode,
            ))
            .unwrap();
        ui.draw(vec![]);
        assert_eq!(ui.studio.main_mode, MainMode::Studio);
        assert!(!ui.studio.on_start());
        assert_eq!(
            ui.studio.doc.as_ref().unwrap().project.order.first(),
            entry.primary_track.as_ref()
        );
    }

    fn legacy_recording(ui: &mut TestUi) -> Arc<Document> {
        let doc = document(ui, &Project::default());
        let file = "sounds/take-01.wav";
        fs::create_dir(doc.dir.join("sounds")).unwrap();
        let wav = nada_gen::Audio::from_stereo(vec![[0.1; 2]; 480])
            .unwrap()
            .to_wav()
            .unwrap();
        fs::write(doc.dir.join(file), wav).unwrap();
        let mut project = doc.project.clone();
        project.sounds.insert(
            "Adem".into(),
            Sound {
                file: file.into(),
                ..Default::default()
            },
        );
        let text = project.to_text().unwrap();
        nada_core::commit(&doc.dir, &text).unwrap();
        let session = Session::from_text(&doc.dir, &text).unwrap();
        Arc::new(Document::new(doc.dir.clone(), text, &session))
    }

    #[test]
    fn legacy_recording_transform_asks_to_share_the_take() {
        let mut ui = ui();
        let doc = legacy_recording(&mut ui);
        ui.studio.sound.mode = crate::panels::Mode::Transform;
        ui.studio.sound.sources[0] = "Adem".into();
        let mut frame = ui.ctx.run_ui(egui::RawInput::default(), |body| {
            ui.studio.sound_maker(body, &doc)
        });
        frame.textures_delta.clear();
        assert!(!text_rects(&frame, "Deel opname en maak takes").is_empty());
    }

    #[test]
    fn legacy_recording_keeps_its_microphone_marker_on_library_import() {
        let mut ui = ui();
        let doc = legacy_recording(&mut ui);
        ui.studio.save_library_sample(&doc, "Adem");
        let library = ui.studio.library.open().unwrap();
        let entries = library.list(&LibraryFilter::default()).unwrap().0;
        assert_eq!(entries.len(), 1);
        let import = library
            .apply(
                &entries[0].id,
                &Project::default(),
                Some(&doc.dir),
                LoadMode::ImportSample,
            )
            .unwrap();
        let sound = &import.project.sounds[&import.imported_sound.unwrap()];
        assert_ne!(sound.file, doc.project.sounds["Adem"].file);
        assert!(sound.is_microphone_recording());
        assert!(!sound.share_microphone);
    }

    #[test]
    fn track_and_wav_stars_save_portable_bundles_and_sample_import_owns_its_media() {
        let mut ui = ui();
        let mut project = fixture_project();
        let doc = document(&mut ui, &project);
        let name = &project.order[0];
        std::fs::create_dir(doc.dir.join("sounds")).unwrap();
        let file = "sounds/hamer.wav";
        let mut writer = hound::WavWriter::create(
            doc.dir.join(file),
            hound::WavSpec {
                channels: 1,
                sample_rate: nada_core::SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..9600 {
            writer
                .write_sample(((i as f32 * 0.20).sin() * 5000.) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
        project.sounds.insert(
            "Hamer".into(),
            Sound {
                file: file.into(),
                ..Default::default()
            },
        );
        let text = project.to_text().unwrap();
        nada_core::commit(&doc.dir, &text).unwrap();
        let session = Session::from_text(&doc.dir, &text).unwrap();
        ui.studio.doc = Some(Arc::new(Document::new(doc.dir.clone(), text, &session)));
        ui.studio.looping = true;
        ui.studio.loop_range = 0. ..2.;
        ui.studio.library_for_project_sounds();
        click_star(
            &mut ui,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(992., 760.)),
        );
        click_star(
            &mut ui,
            egui::Rect::from_min_max(egui::pos2(992., 0.), egui::pos2(1280., 760.)),
        );
        let library = ui.studio.library.open().unwrap();
        let (entries, warnings) = library.list(&LibraryFilter::default()).unwrap();
        assert!(warnings.is_empty());
        let track = entries
            .iter()
            .find(|entry| entry.origin == LibraryOrigin::Studio)
            .unwrap();
        let sample = entries
            .iter()
            .find(|entry| entry.origin == LibraryOrigin::Opname)
            .unwrap();
        let (_, cut) = library.get(&track.id).unwrap();
        assert_eq!(cut.order, std::slice::from_ref(name));
        assert_eq!(cut.tracks[name].instrument, project.tracks[name].instrument);
        assert!(cut.sounds.is_empty());
        assert!((track.duration_s - 120. / project.tempo_bpm).abs() < 0.001);
        assert_eq!(sample.kind, LibraryKind::Sample);
        assert_eq!(sample.peaks.len(), 256);
        ui.studio.open_library_drawer(false);
        for saving in [true, false] {
            ui.studio.pending = saving;
            ui.studio.audio_capture = (!saving).then_some(false);
            assert!(
                ui.studio
                    .stage_library_import(&sample.id, LoadMode::ImportSample)
                    .is_err()
            );
            assert!(ui.studio.pending_change.is_none());
            assert_eq!(
                std::fs::read_dir(doc.dir.join("sounds")).unwrap().count(),
                1
            );
        }
        ui.studio.pending = false;
        ui.studio.audio_capture = None;
        ui.studio.drop_library_entry(&sample.id, None);
        let draft = ui.studio.pending_change.as_ref().unwrap();
        assert_eq!(draft.generated_files.len(), 1);
        let media = draft.generated_files[0].clone();
        let project = Project::parse(&draft.proposed_text).unwrap();
        assert!(project.tracks.values().any(|track| {
            track
                .clips
                .iter()
                .any(|clip| matches!(clip, nada_core::project::Clip::Audio(_)))
        }));
        assert!(media.exists());
        ui.studio.discard_change();
        assert!(!media.exists());
    }
}
