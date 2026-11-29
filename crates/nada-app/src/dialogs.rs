//! The operating system's own file choosers, the export dialog, the API key editor, WAV import,
//! and what the Paint tab reads and writes: images in, painted sound out. Each part stands
//! alone: the studio owns the state and acts on what comes back.
use crate::theme::*;
use eframe::egui::{
    self, Align, Align2, FontId, Grid, Key, Layout, ProgressBar, Sense, Stroke, StrokeKind,
    TextEdit, Ui, Vec2, vec2,
};
use nada_core::{Project, project::Sound};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};
use toml_edit::{DocumentMut, Item, Value};

pub const NO_DIALOG: &str = "No native file dialog available";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chooser {
    Zenity,
    Kdialog,
    Osascript,
    PowerShell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Folder,
    OpenWav,
    OpenImage,
    SaveWav,
    SaveMp3,
}

/// A native chooser open on its own thread, so the studio keeps drawing.
pub struct FileDialogJob {
    receiver: mpsc::Receiver<Option<PathBuf>>,
}

impl FileDialogJob {
    /// `None` while the chooser is open. Then `Some`: the chosen path, or `None` for a cancel.
    pub fn poll(&self) -> Option<Option<PathBuf>> {
        match self.receiver.try_recv() {
            Ok(choice) => Some(choice),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// Ask for a folder. `Err(NO_DIALOG)` means there is no chooser here; keep the typed path.
pub fn pick_folder(
    ctx: &egui::Context,
    title: &str,
    start: Option<&Path>,
) -> Result<FileDialogJob, String> {
    open(ctx, Pick::Folder, title, start)
}

/// Ask for an existing WAV file, starting in the folder `start`.
pub fn pick_wav_file(
    ctx: &egui::Context,
    title: &str,
    start: Option<&Path>,
) -> Result<FileDialogJob, String> {
    open(ctx, Pick::OpenWav, title, start)
}

/// Ask for an existing PNG or JPEG image, starting in the folder `start`.
pub fn pick_image_file(
    ctx: &egui::Context,
    title: &str,
    start: Option<&Path>,
) -> Result<FileDialogJob, String> {
    open(ctx, Pick::OpenImage, title, start)
}

/// Ask where to save a WAV file. `suggested` is the whole proposed path; the answer ends in `.wav`.
pub fn save_wav_file(
    ctx: &egui::Context,
    title: &str,
    suggested: Option<&Path>,
) -> Result<FileDialogJob, String> {
    open(ctx, Pick::SaveWav, title, suggested)
}

/// Ask where to save an MP3 file. `suggested` is the whole proposed path; the answer ends in `.mp3`.
pub fn save_mp3_file(
    ctx: &egui::Context,
    title: &str,
    suggested: Option<&Path>,
) -> Result<FileDialogJob, String> {
    open(ctx, Pick::SaveMp3, title, suggested)
}

fn open(
    ctx: &egui::Context,
    pick: Pick,
    title: &str,
    start: Option<&Path>,
) -> Result<FileDialogJob, String> {
    let chooser = if cfg!(target_os = "windows") {
        Chooser::PowerShell
    } else if cfg!(target_os = "macos") {
        Chooser::Osascript
    } else {
        let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        desktop_chooser(set("WAYLAND_DISPLAY") || set("DISPLAY"), |program| {
            env::var_os("PATH")
                .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join(program).is_file()))
        })
        .ok_or(NO_DIALOG)?
    };
    let ctx = ctx.clone();
    run(command(chooser, pick, title, start), pick, move || {
        ctx.request_repaint()
    })
}

/// Linux and the other Unix desktops: zenity first, then kdialog, and nothing without a display.
fn desktop_chooser(display: bool, installed: impl Fn(&str) -> bool) -> Option<Chooser> {
    [("zenity", Chooser::Zenity), ("kdialog", Chooser::Kdialog)]
        .into_iter()
        .find(|(program, _)| display && installed(program))
        .map(|(_, chooser)| chooser)
}

/// Start the chooser now, so a missing program is an error at once, and wait for it elsewhere.
fn run(
    mut command: Command,
    pick: Pick,
    done: impl FnOnce() + Send + 'static,
) -> Result<FileDialogJob, String> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| NO_DIALOG)?;
    let (send, receiver) = mpsc::channel();
    thread::spawn(move || {
        let choice = child
            .wait_with_output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| chosen(&output.stdout))
            .map(|path| {
                if pick == Pick::SaveWav && !is_wav(&path) {
                    let mut name = path.into_os_string();
                    name.push(".wav");
                    PathBuf::from(name)
                } else if pick == Pick::SaveMp3 && !is_mp3(&path) {
                    let mut name = path.into_os_string();
                    name.push(".mp3");
                    PathBuf::from(name)
                } else {
                    path
                }
            });
        let _ = send.send(choice);
        done();
    });
    Ok(FileDialogJob { receiver })
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

fn is_mp3(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
}

/// The path a chooser printed, without its line ending.
fn chosen(stdout: &[u8]) -> Option<PathBuf> {
    let end = stdout
        .iter()
        .rposition(|byte| !matches!(byte, b'\n' | b'\r'))?
        + 1;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(&stdout[..end])))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(stdout[..end].to_vec())
            .ok()
            .map(PathBuf::from)
    }
}

/// Every chooser is run directly, never through a shell, and the title and paths travel as
/// whole arguments or environment values, so nothing in them is ever read as code.
fn command(chooser: Chooser, pick: Pick, title: &str, start: Option<&Path>) -> Command {
    // For a save, `start` is the proposed file: split it into its folder and its name.
    let (folder, name) = match (pick, start) {
        (Pick::SaveWav | Pick::SaveMp3, Some(path)) => (
            path.parent().filter(|dir| !dir.as_os_str().is_empty()),
            path.file_name(),
        ),
        (_, folder) => (folder, None),
    };
    match chooser {
        Chooser::Zenity => {
            let mut command = Command::new("zenity");
            command
                .arg("--file-selection")
                .arg(format!("--title={title}"));
            match pick {
                Pick::Folder => command.arg("--directory"),
                Pick::OpenWav => command.arg("--file-filter=WAV audio | *.wav *.WAV"),
                Pick::OpenImage => {
                    command.arg("--file-filter=Images | *.png *.jpg *.jpeg *.PNG *.JPG *.JPEG")
                }
                // zenity 4 always asks before overwriting; its old flag for that is on the way out.
                Pick::SaveWav => command
                    .arg("--save")
                    .arg("--file-filter=WAV audio | *.wav *.WAV"),
                Pick::SaveMp3 => command
                    .arg("--save")
                    .arg("--file-filter=MP3 audio | *.mp3 *.MP3"),
            };
            if let Some(start) = start {
                let mut place = OsString::from("--filename=");
                place.push(start);
                if !matches!(pick, Pick::SaveWav | Pick::SaveMp3) {
                    place.push("/");
                }
                command.arg(place);
            }
            command
        }
        Chooser::Kdialog => {
            let mut command = Command::new("kdialog");
            command.arg("--title").arg(title).arg(match pick {
                Pick::Folder => "--getexistingdirectory",
                Pick::OpenWav | Pick::OpenImage => "--getopenfilename",
                Pick::SaveWav | Pick::SaveMp3 => "--getsavefilename",
            });
            command.arg(start.unwrap_or(Path::new(".")));
            match pick {
                Pick::Folder => {}
                Pick::OpenImage => {
                    command.arg("Images (*.png *.jpg *.jpeg *.PNG *.JPG *.JPEG)");
                }
                Pick::OpenWav | Pick::SaveWav => {
                    command.arg("WAV audio (*.wav *.WAV)");
                }
                Pick::SaveMp3 => {
                    command.arg("MP3 audio (*.mp3 *.MP3)");
                }
            }
            command
        }
        Chooser::Osascript => {
            let place = if folder.is_some() {
                " default location (POSIX file (item 2 of argv))"
            } else {
                ""
            };
            let ask = match pick {
                Pick::Folder => "choose folder with prompt (item 1 of argv)".to_owned(),
                Pick::OpenWav => {
                    "choose file with prompt (item 1 of argv) of type {\"wav\", \"wave\"}".into()
                }
                Pick::OpenImage => {
                    "choose file with prompt (item 1 of argv) of type {\"png\", \"jpg\", \"jpeg\"}"
                        .into()
                }
                Pick::SaveWav | Pick::SaveMp3 => {
                    "choose file name with prompt (item 1 of argv) default name (item 3 of argv)"
                        .into()
                }
            };
            let default_name = if pick == Pick::SaveMp3 {
                "mix.mp3"
            } else {
                "mix.wav"
            };
            let mut command = Command::new("osascript");
            command
                .arg("-e")
                .arg(format!(
                    "on run argv\nreturn POSIX path of ({ask}{place})\nend run"
                ))
                .arg(title)
                .arg(folder.unwrap_or(Path::new("")))
                .arg(name.unwrap_or(default_name.as_ref()));
            command
        }
        Chooser::PowerShell => {
            let dialog = match pick {
                Pick::Folder => {
                    "$d = New-Object System.Windows.Forms.FolderBrowserDialog; \
                     $d.Description = $env:NADA_DIALOG_TITLE; \
                     if ($env:NADA_DIALOG_FOLDER) { $d.SelectedPath = $env:NADA_DIALOG_FOLDER }; \
                     if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.SelectedPath) } else { exit 1 }"
                }
                Pick::OpenWav => {
                    "$d = New-Object System.Windows.Forms.OpenFileDialog; \
                     $d.Title = $env:NADA_DIALOG_TITLE; \
                     $d.Filter = 'WAV audio (*.wav)|*.wav'; \
                     if ($env:NADA_DIALOG_FOLDER) { $d.InitialDirectory = $env:NADA_DIALOG_FOLDER }; \
                     if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) } else { exit 1 }"
                }
                Pick::OpenImage => {
                    "$d = New-Object System.Windows.Forms.OpenFileDialog; \
                     $d.Title = $env:NADA_DIALOG_TITLE; \
                     $d.Filter = 'Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg'; \
                     if ($env:NADA_DIALOG_FOLDER) { $d.InitialDirectory = $env:NADA_DIALOG_FOLDER }; \
                     if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) } else { exit 1 }"
                }
                Pick::SaveWav => {
                    "$d = New-Object System.Windows.Forms.SaveFileDialog; \
                     $d.Title = $env:NADA_DIALOG_TITLE; \
                     $d.Filter = 'WAV audio (*.wav)|*.wav'; \
                     $d.DefaultExt = 'wav'; \
                     if ($env:NADA_DIALOG_FOLDER) { $d.InitialDirectory = $env:NADA_DIALOG_FOLDER }; \
                     if ($env:NADA_DIALOG_NAME) { $d.FileName = $env:NADA_DIALOG_NAME }; \
                     if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) } else { exit 1 }"
                }
                Pick::SaveMp3 => {
                    "$d = New-Object System.Windows.Forms.SaveFileDialog; \
                     $d.Title = $env:NADA_DIALOG_TITLE; \
                     $d.Filter = 'MP3 audio (*.mp3)|*.mp3'; \
                     $d.DefaultExt = 'mp3'; \
                     if ($env:NADA_DIALOG_FOLDER) { $d.InitialDirectory = $env:NADA_DIALOG_FOLDER }; \
                     if ($env:NADA_DIALOG_NAME) { $d.FileName = $env:NADA_DIALOG_NAME }; \
                     if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) } else { exit 1 }"
                }
            };
            let mut command = Command::new("powershell");
            command
                .args(["-NoProfile", "-STA", "-Command"])
                .arg(format!(
                    "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
                     Add-Type -AssemblyName System.Windows.Forms; {dialog}"
                ))
                .env("NADA_DIALOG_TITLE", title)
                .env("NADA_DIALOG_FOLDER", folder.unwrap_or(Path::new("")))
                .env("NADA_DIALOG_NAME", name.unwrap_or_default());
            #[cfg(windows)]
            {
                // CREATE_NO_WINDOW: no console flashes up behind the chooser.
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            command
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportScope {
    FullPiece,
    /// The loop or the selection; the studio knows which beats that is.
    Range,
    /// One file per track, in a folder.
    Stems,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Float32,
    Pcm24,
    Pcm16,
    Mp3,
}

/// What the person asked for when they pressed Export.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    /// A WAV file, or a folder when the scope is stems.
    pub path: PathBuf,
    /// Set when no explicit `export_path` was chosen so publish-time atomic unique naming
    /// (`mix-24bit.wav`, `mix-24bit-2.wav`, …) never overwrites a file created while AI Master ran.
    pub unnamed_default: Option<(PathBuf, String)>,
    pub scope: ExportScope,
    pub format: ExportFormat,
    pub sample_rate: u32,
    /// Seconds to keep after the last clip; `None` renders until the tail is silent.
    pub tail_seconds: Option<f32>,
    /// True-peak ceiling in dBTP to normalise to; `None` leaves the level alone.
    pub normalize_dbtp: Option<f32>,
}

fn default_export_name(scope: ExportScope, format: ExportFormat) -> &'static str {
    if scope == ExportScope::Stems {
        "mix"
    } else if format == ExportFormat::Mp3 {
        "mix.mp3"
    } else {
        "mix.wav"
    }
}

pub struct ExportDialogState {
    pub path: String,
    pub scope: ExportScope,
    pub format: ExportFormat,
    pub sample_rate: u32,
    pub fixed_tail: bool,
    pub tail_seconds: f32,
    pub normalize_dbtp: Option<f32>,
    /// Set this from 0 to 1 while the export renders; the dialog then shows the bar and locks.
    pub progress: Option<f32>,
    pub error: Option<String>,
    project_dir: PathBuf,
    default_name: &'static str,
    default_target: PathBuf,
    custom_path: bool,
    browse: Option<FileDialogJob>,
}

impl ExportDialogState {
    pub fn new(project_dir: &Path) -> Self {
        let default_name = default_export_name(ExportScope::FullPiece, ExportFormat::Float32);
        let default_target = nada_core::export::unique_export_path(project_dir, default_name);
        Self {
            path: default_target.display().to_string(),
            scope: ExportScope::FullPiece,
            format: ExportFormat::Float32,
            sample_rate: 48_000,
            fixed_tail: false,
            tail_seconds: 2.,
            normalize_dbtp: None,
            progress: None,
            error: None,
            project_dir: project_dir.to_path_buf(),
            default_name,
            default_target,
            custom_path: false,
            browse: None,
        }
    }

    fn is_untouched_default(&self) -> bool {
        !self.custom_path
            && Path::new(self.path.trim()) == self.default_target
            && self.default_name == default_export_name(self.scope, self.format)
    }

    fn sync_default_or_retarget(&mut self, prev_scope: ExportScope, prev_format: ExportFormat) {
        if !self.custom_path
            && Path::new(self.path.trim()) == self.default_target
            && self.default_name == default_export_name(prev_scope, prev_format)
        {
            self.default_name = default_export_name(self.scope, self.format);
            self.default_target =
                nada_core::export::unique_export_path(&self.project_dir, self.default_name);
            self.path = self.default_target.display().to_string();
        } else {
            self.path = retarget_for_format(
                &self.path,
                self.scope == ExportScope::Stems,
                self.format == ExportFormat::Mp3,
            );
        }
    }

    pub fn settings(&self) -> ExportSettings {
        let path = PathBuf::from(self.path.trim());
        let unnamed_default = self
            .is_untouched_default()
            .then(|| (self.project_dir.clone(), self.default_name.to_owned()));
        ExportSettings {
            path,
            unnamed_default,
            scope: self.scope,
            format: self.format,
            sample_rate: self.sample_rate,
            tail_seconds: self.fixed_tail.then_some(self.tail_seconds),
            normalize_dbtp: self.normalize_dbtp,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportDialogAction {
    None,
    Export(ExportSettings),
    /// Stop the export if one is running, otherwise close the dialog.
    Cancel,
}

/// A mix is a file and stems are a folder: `…/mix.wav`, `…/mix.mp3`, and `…/mix` name each other.
#[cfg(test)]
fn retarget(path: &str, stems: bool) -> String {
    retarget_for_format(path, stems, false)
}

fn retarget_for_format(path: &str, stems: bool, mp3: bool) -> String {
    let path = path.trim();
    if path.is_empty() {
        return String::new();
    }
    let p = Path::new(path);
    if stems {
        if is_wav(p) || is_mp3(p) {
            p.with_extension("").display().to_string()
        } else {
            path.to_owned()
        }
    } else if mp3 {
        if is_mp3(p) {
            path.to_owned()
        } else if is_wav(p) {
            p.with_extension("mp3").display().to_string()
        } else {
            format!("{}.mp3", path.trim_end_matches(['/', '\\']))
        }
    } else if is_wav(p) {
        path.to_owned()
    } else if is_mp3(p) {
        p.with_extension("wav").display().to_string()
    } else {
        format!("{}.wav", path.trim_end_matches(['/', '\\']))
    }
}

fn choices<T: Copy + PartialEq>(ui: &mut Ui, name: &str, value: &mut T, options: &[(T, &str)]) {
    ui.label(label(name));
    ui.horizontal_wrapped(|ui| {
        for (option, text) in options {
            if action(ui, text, value == option).clicked() {
                *value = *option;
            }
        }
    });
    ui.end_row();
}

/// The export dialog. `range_available` says whether there is a loop or selection to export.
pub fn draw_export_dialog(
    ctx: &egui::Context,
    state: &mut ExportDialogState,
    range_available: bool,
) -> ExportDialogAction {
    if let Some(choice) = state.browse.as_ref().and_then(FileDialogJob::poll) {
        state.browse = None;
        if let Some(path) = choice {
            state.path = path.display().to_string();
            state.custom_path = true;
        }
    }
    if state.scope == ExportScope::Range && !range_available {
        state.scope = ExportScope::FullPiece;
    }
    let running = state.progress.is_some();
    let mut open = true;
    let mut result = ExportDialogAction::None;
    egui::Window::new("Export")
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_width(520.);
            ui.add_enabled_ui(!running, |ui| {
                Grid::new("export")
                    .num_columns(2)
                    .spacing(vec2(14., 9.))
                    .show(ui, |ui| {
                        let stems = state.scope == ExportScope::Stems;
                        let mp3 = state.format == ExportFormat::Mp3;
                        ui.label(label("TO"));
                        ui.horizontal(|ui| {
                            let to_edit = ui.add(
                                TextEdit::singleline(&mut state.path)
                                    .desired_width(330.)
                                    .hint_text(if stems {
                                        "Folder for the stems"
                                    } else if mp3 {
                                        "Path to MP3"
                                    } else {
                                        "Path to WAV"
                                    }),
                            );
                            if to_edit.changed() {
                                state.custom_path = true;
                            }
                            let browse = ui.add_enabled(
                                state.browse.is_none(),
                                egui::Button::new(strong("Browse…", 12.)),
                            );
                            if browse.clicked() {
                                let at = PathBuf::from(state.path.trim());
                                let at = (!at.as_os_str().is_empty()).then_some(at.as_path());
                                let job = if stems {
                                    pick_folder(ui.ctx(), "Folder for the stems", at)
                                } else if mp3 {
                                    save_mp3_file(ui.ctx(), "Export MP3", at)
                                } else {
                                    save_wav_file(ui.ctx(), "Export mix", at)
                                };
                                match job {
                                    Ok(job) => state.browse = Some(job),
                                    Err(error) => {
                                        state.error = Some(format!("{error}. Type the path."));
                                    }
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(label("SCOPE"));
                        ui.horizontal(|ui| {
                            let prev_scope = state.scope;
                            let mut scope = state.scope;
                            for (option, text, enabled) in [
                                (ExportScope::FullPiece, "Full piece", true),
                                (
                                    ExportScope::Range,
                                    "Loop / Selection range",
                                    range_available,
                                ),
                                (ExportScope::Stems, "All tracks as stems", true),
                            ] {
                                ui.add_enabled_ui(enabled, |ui| {
                                    if action(ui, text, scope == option).clicked() {
                                        scope = option;
                                    }
                                });
                            }
                            if scope != prev_scope {
                                state.scope = scope;
                                state.sync_default_or_retarget(prev_scope, state.format);
                            }
                        });
                        ui.end_row();

                        let prev_format = state.format;
                        choices(
                            ui,
                            "FORMAT",
                            &mut state.format,
                            &[
                                (ExportFormat::Float32, "32-bit float WAV"),
                                (ExportFormat::Pcm24, "24-bit PCM"),
                                (ExportFormat::Pcm16, "16-bit PCM"),
                                (ExportFormat::Mp3, "320 kbps MP3"),
                            ],
                        );
                        if state.format != prev_format {
                            state.sync_default_or_retarget(state.scope, prev_format);
                        }
                        if state.format == ExportFormat::Mp3 && state.sample_rate > 48_000 {
                            state.sample_rate = 48_000;
                        }
                        let rate_choices: &[(u32, &str)] = if state.format == ExportFormat::Mp3 {
                            &[(48_000, "48 kHz"), (44_100, "44.1 kHz")]
                        } else {
                            &[(48_000, "48 kHz"), (44_100, "44.1 kHz"), (96_000, "96 kHz")]
                        };
                        choices(ui, "SAMPLE RATE", &mut state.sample_rate, rate_choices);
                        ui.label(label("TAIL"));
                        ui.horizontal(|ui| {
                            for (fixed, text) in
                                [(false, "Auto (until silent)"), (true, "Fixed seconds")]
                            {
                                if action(ui, text, state.fixed_tail == fixed).clicked() {
                                    state.fixed_tail = fixed;
                                }
                            }
                            if state.fixed_tail {
                                ui.add(
                                    egui::DragValue::new(&mut state.tail_seconds)
                                        .range(0.0..=60.)
                                        .speed(0.1)
                                        .fixed_decimals(1)
                                        .suffix(" s"),
                                );
                            }
                        });
                        ui.end_row();
                        choices(
                            ui,
                            "NORMALIZE",
                            &mut state.normalize_dbtp,
                            &[
                                (None, "Off"),
                                (Some(-1.), "−1.0 dBTP"),
                                (Some(-0.5), "−0.5 dBTP"),
                            ],
                        );
                    });
            });
            ui.add_space(10.);
            if let Some(progress) = state.progress {
                ui.add(
                    ProgressBar::new(progress.clamp(0., 1.))
                        .desired_width(ui.available_width())
                        .desired_height(8.)
                        .fill(SAFFRON),
                );
                ui.add_space(4.);
                ui.label(small(format!(
                    "Exporting · {:.0}%",
                    progress.clamp(0., 1.) * 100.
                )));
            } else if let Some(error) = &state.error {
                ui.label(small(error).color(CLIP));
            }
            ui.add_space(6.);
            let row = vec2(ui.available_width(), 26.);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                let ready = !running && !state.path.trim().is_empty();
                ui.add_enabled_ui(ready, |ui| {
                    if action(ui, "Export", true).clicked() {
                        state.error = None;
                        result = ExportDialogAction::Export(state.settings());
                    }
                });
                if action(ui, "Cancel", false).clicked() {
                    result = ExportDialogAction::Cancel;
                }
            });
        });
    if !open || (!running && ctx.input(|i| i.key_pressed(Key::Escape))) {
        result = ExportDialogAction::Cancel;
    }
    result
}

/// The keys Nada knows, as (group, variable, service).
pub const API_KEYS: [(&str, &str, &str); 6] = [
    ("ASSISTANT", "ANTHROPIC_API_KEY", "Claude"),
    ("ASSISTANT", "GEMINI_API_KEY", "Gemini"),
    ("ASSISTANT", "OPENAI_API_KEY", "OpenAI"),
    ("SOUND GENERATION", "STABILITY_API_KEY", "Stability AI"),
    ("SOUND GENERATION", "ELEVENLABS_API_KEY", "ElevenLabs"),
    ("SOUND GENERATION", "FAL_KEY", "fal.ai"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStatus {
    Environment,
    File,
    Missing,
}

impl KeyStatus {
    pub fn text(self) -> &'static str {
        match self {
            Self::Environment => "Configured (env)",
            Self::File => "Configured (keys.toml)",
            Self::Missing => "Missing",
        }
    }
}

/// `keys.toml` in `NADA_CONFIG_DIR`, or else in Nada's own config folder.
pub fn keys_path() -> Option<PathBuf> {
    env::var_os("NADA_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("keys.toml"))
        .or_else(nada_gen::config_path)
}

/// Where each of `API_KEYS` comes from. The environment wins, as it does when a key is used.
pub fn key_statuses(
    path: Option<&Path>,
    environment: impl Fn(&str) -> Option<String>,
) -> [KeyStatus; 6] {
    let file = path
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| text.parse::<DocumentMut>().ok());
    API_KEYS.map(|(_, name, _)| {
        if environment(name).is_some_and(|value| !value.trim().is_empty()) {
            KeyStatus::Environment
        } else if file
            .as_ref()
            .and_then(|file| file.get(name))
            .and_then(Item::as_str)
            .is_some_and(|value| !value.trim().is_empty())
        {
            KeyStatus::File
        } else {
            KeyStatus::Missing
        }
    })
}

/// Write the given keys into `keys.toml` and return how many were written. A key left empty is
/// not touched, and neither is anything else in the file. No error ever quotes a key.
pub fn save_keys(path: &Path, keys: &[(&str, &str)]) -> Result<usize, String> {
    let entered: Vec<(&str, &str)> = keys
        .iter()
        .map(|(name, value)| (*name, value.trim()))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    if let Some((name, _)) = entered
        .iter()
        .find(|(_, value)| !value.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return Err(format!(
            "{name} has spaces or unusual characters. Paste the key alone."
        ));
    }
    if entered.is_empty() {
        return Ok(0);
    }
    // Follow a link, so a keys.toml kept elsewhere stays where it is.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    // The parser's own message may quote the file, so it is not passed on.
    let mut file: DocumentMut = text.parse().map_err(|_| {
        format!(
            "{} is not valid TOML. Repair or remove it, then save again.",
            path.display()
        )
    })?;
    for (name, value) in &entered {
        match file.get_mut(name).and_then(Item::as_value_mut) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = Value::from(*value);
                *old.decor_mut() = decor;
            }
            None => file[name] = toml_edit::value(*value),
        }
    }
    let folder = path.parent().ok_or("keys.toml needs a folder")?;
    // Written beside the file and moved over it: the keys are never half there, and on Unix
    // only the owner can read them from the first byte on.
    let draft = folder.join("keys.toml.new");
    let write = || {
        fs::create_dir_all(folder)?;
        match fs::remove_file(&draft) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut draft_file = options.open(&draft)?;
        draft_file.write_all(file.to_string().as_bytes())?;
        draft_file.sync_all()?;
        drop(draft_file);
        fs::rename(&draft, path)
    };
    write().map_err(|error| {
        let _ = fs::remove_file(&draft);
        format!("Could not write {}: {error}", path.display())
    })?;
    Ok(entered.len())
}

/// The key editor's state. The fields start empty and only ever hold what was just pasted:
/// saved keys are never read back into the studio.
pub struct ApiKeysPanelState {
    path: Option<PathBuf>,
    entered: [String; 6],
    shown: [bool; 6],
    status: [KeyStatus; 6],
    /// The outcome of the last save, shown under the fields.
    pub note: Option<Result<String, String>>,
}

impl ApiKeysPanelState {
    pub fn load() -> Self {
        Self::at(keys_path())
    }

    pub fn at(path: Option<PathBuf>) -> Self {
        let mut state = Self {
            path,
            entered: Default::default(),
            shown: [false; 6],
            status: [KeyStatus::Missing; 6],
            note: None,
        };
        state.refresh();
        state
    }

    pub fn refresh(&mut self) {
        self.status = key_statuses(self.path.as_deref(), |name| env::var(name).ok());
    }

    pub fn status(&self) -> [KeyStatus; 6] {
        self.status
    }

    /// Save what was pasted, clear the fields, and look again at where each key comes from.
    pub fn save(&mut self) -> bool {
        let Some(path) = &self.path else {
            self.note = Some(Err("Nada's config folder could not be found.".into()));
            return false;
        };
        let keys: Vec<(&str, &str)> = API_KEYS
            .iter()
            .zip(&self.entered)
            .map(|((_, name, _), value)| (*name, value.as_str()))
            .collect();
        let saved = save_keys(path, &keys);
        if saved.is_ok() {
            self.entered = Default::default();
            self.shown = [false; 6];
            self.refresh();
        }
        let done = saved.as_ref().is_ok_and(|count| *count > 0);
        self.note = Some(saved.map(|count| match count {
            0 => "Nothing to save. Paste a key first.".into(),
            1 => "Saved 1 key".into(),
            n => format!("Saved {n} keys"),
        }));
        done
    }
}

fn status_pill(ui: &mut Ui, status: KeyStatus) {
    let (rect, _) = ui.allocate_exact_size(vec2(134., 18.), Sense::hover());
    let found = status != KeyStatus::Missing;
    let p = ui.painter();
    p.rect_filled(
        rect,
        9.,
        if found {
            SAFFRON.gamma_multiply(0.22)
        } else {
            FIELD
        },
    );
    p.rect_stroke(
        rect,
        9.,
        Stroke::new(1.0_f32, if found { SAFFRON } else { LINE }),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        status.text(),
        FontId::proportional(10.5),
        if found { GOLD } else { MUTED },
    );
}

/// An eye, struck through while the key is hidden.
fn eye_toggle(ui: &mut Ui, shown: &mut bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(22., 20.), Sense::click());
    if response.clicked() {
        *shown = !*shown;
    }
    let color = if response.hovered() { BONE } else { MUTED };
    let c = rect.center();
    let lid = |side: f32| {
        (0..=12)
            .map(|i| {
                let t = i as f32 / 12.;
                c + vec2(
                    (t - 0.5) * 14.,
                    side * 4.2 * (t * std::f32::consts::PI).sin(),
                )
            })
            .collect::<Vec<_>>()
    };
    let p = ui.painter();
    p.add(egui::Shape::line(lid(-1.), Stroke::new(1.2_f32, color)));
    p.add(egui::Shape::line(lid(1.), Stroke::new(1.2_f32, color)));
    p.circle_filled(c, 2., color);
    if !*shown {
        p.line_segment(
            [c + vec2(-6., 6.), c + vec2(6., -6.)],
            Stroke::new(1.4_f32, color),
        );
    }
    response.on_hover_text(if *shown { "Hide" } else { "Show" });
}

/// The API key editor for Studio settings. Returns true in the frame the keys were saved, so
/// the studio can look for them again.
pub fn draw_api_keys_section(ui: &mut Ui, state: &mut ApiKeysPanelState) -> bool {
    let mut group = "";
    for (i, (heading, name, service)) in API_KEYS.into_iter().enumerate() {
        if heading != group {
            group = heading;
            ui.add_space(4.);
            ui.label(label(heading));
        }
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(132., 22.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(132.);
                    ui.label(small(name)).on_hover_text(service);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_pill(ui, state.status[i]);
                eye_toggle(ui, &mut state.shown[i]);
                ui.add(
                    TextEdit::singleline(&mut state.entered[i])
                        .password(!state.shown[i])
                        .desired_width(ui.available_width())
                        .font(FontId::proportional(12.))
                        .hint_text(if state.status[i] == KeyStatus::File {
                            "Paste to replace"
                        } else {
                            "Paste key"
                        }),
                );
            });
        });
    }
    ui.add_space(4.);
    let place = state
        .path
        .as_ref()
        .map_or_else(|| "keys.toml".into(), |path| path.display().to_string());
    ui.label(small(format!(
        "Saved in {place}. A key set in the environment is used first."
    )));
    let mut saved = false;
    ui.horizontal(|ui| {
        let pasted = state.entered.iter().any(|value| !value.trim().is_empty());
        if action(ui, "Save keys", pasted).clicked() {
            saved = state.save();
        }
        match &state.note {
            Some(Ok(text)) => ui.label(small(text).color(GOLD)),
            Some(Err(text)) => ui.label(small(text).color(CLIP)),
            None => ui.label(""),
        };
    });
    saved
}

/// A WAV copied into the project, ready to be added to `project.sounds` under `name`.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedSound {
    pub name: String,
    /// `file` is the project-relative path, `sounds/<name>.wav`.
    pub sound: Sound,
    pub seconds: f64,
}

/// A sound name from a file name: lower-case ASCII letters, digits, underscores and hyphens.
fn slug(stem: &str) -> String {
    let mut name = String::new();
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(48);
    let name = name.trim_end_matches('-');
    if name.is_empty() {
        "sound".into()
    } else {
        name.into()
    }
}

/// Copy an outside WAV into `<project>/sounds` under a name no sound or file there has yet.
/// The file is checked first, so a broken one never lands in the project; the source is left
/// as it is, and adding the sound to the project is up to the caller.
pub fn import_wav_into_project(
    project_dir: &Path,
    project: &Project,
    source: &Path,
) -> Result<ImportedSound, String> {
    let shown = source.display();
    let reader = hound::WavReader::open(source)
        .map_err(|e| format!("{shown} is not a WAV file Nada can read: {e}"))?;
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels) || spec.sample_rate == 0 {
        return Err(format!("{shown}: expected mono or stereo audio"));
    }
    if !matches!(
        (spec.sample_format, spec.bits_per_sample),
        (hound::SampleFormat::Float, 32) | (hound::SampleFormat::Int, 8 | 16 | 24 | 32)
    ) {
        return Err(format!("{shown}: expected PCM 8/16/24/32 or float32 WAV"));
    }
    if reader.duration() == 0 {
        return Err(format!("{shown} has no audio in it"));
    }
    let seconds = f64::from(reader.duration()) / f64::from(spec.sample_rate);
    drop(reader);

    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let (name, path, mut file) = claim_sound(project_dir, project, &stem)?;
    let copied = fs::File::open(source).and_then(|mut from| io::copy(&mut from, &mut file));
    drop(file);
    if let Err(error) = copied {
        let _ = fs::remove_file(path);
        return Err(format!("Could not copy {shown}: {error}"));
    }
    Ok(ImportedSound {
        sound: Sound {
            file: format!("sounds/{name}.wav"),
            ..Sound::default()
        },
        name,
        seconds,
    })
}

/// Make `<project>/sounds` and claim a name in it that no sound or file there has yet. The
/// claim is the empty `<name>.wav` itself, so two arrivals can never be given the same name.
fn claim_sound(
    project_dir: &Path,
    project: &Project,
    base: &str,
) -> Result<(String, PathBuf, fs::File), String> {
    let folder = project_dir.join("sounds");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let inside = folder.canonicalize().and_then(|folder| {
        project_dir
            .canonicalize()
            .map(|dir| folder.starts_with(dir))
    });
    if !inside.map_err(|e| e.to_string())? {
        return Err("The sounds directory must be inside the project.".into());
    }
    let base = slug(base);
    (1..)
        .find_map(|i| {
            let name = if i == 1 {
                base.clone()
            } else {
                format!("{base}-{i}")
            };
            if project.sounds.contains_key(&name) {
                return None;
            }
            let path = folder.join(format!("{name}.wav"));
            match fs::File::create_new(&path) {
                Ok(file) => Some(Ok((name, path, file))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e.to_string())),
            }
        })
        .expect("a free name")
}

/// Write a sound painted in Nada into `<project>/sounds` as a stereo 48 kHz float WAV, under a
/// name made from `base_name` that no sound or file there has yet. The audio is written beside
/// its place and moved in, so the name never holds half a sound. `prompt_note` says how it was
/// made, and adding the sound to the project is up to the caller.
pub fn save_painted_wav_into_project(
    project_dir: &Path,
    project: &Project,
    base_name: &str,
    frames: &[nada_core::Frame],
    prompt_note: Option<&str>,
) -> Result<ImportedSound, String> {
    let audio = nada_gen::Audio::from_stereo(frames.to_vec())
        .map_err(|e| format!("The painted sound cannot be saved: {e}"))?;
    let (name, path, claim) = claim_sound(project_dir, project, base_name)?;
    drop(claim);
    let draft = path.with_extension("wav.new");
    let _ = fs::remove_file(&draft);
    let written = audio
        .save_wav(&draft)
        .map_err(|e| e.to_string())
        .and_then(|()| fs::rename(&draft, &path).map_err(|e| e.to_string()));
    if let Err(error) = written {
        let _ = fs::remove_file(&draft);
        let _ = fs::remove_file(&path);
        return Err(format!("Could not write {}: {error}", path.display()));
    }
    Ok(ImportedSound {
        sound: Sound {
            file: format!("sounds/{name}.wav"),
            prompt: prompt_note
                .map(str::trim)
                .filter(|note| !note.is_empty())
                .map(str::to_owned),
            provider: Some("Nada".into()),
            model: Some("paint".into()),
            ..Sound::default()
        },
        name,
        seconds: audio.seconds(),
    })
}

/// A picture decoded for the Paint canvas: 8-bit RGBA with straight alpha, row by row from the
/// top, at most `IMAGE_CANVAS_SIDE` pixels on its longest side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedImage {
    /// The file's stem as a name a sound made from it can carry.
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The largest image file Nada opens, and the largest picture it decodes.
const IMAGE_FILE_BYTES: u64 = 32 << 20;
const IMAGE_SOURCE_SIDE: u32 = 8192;
/// What a larger picture is scaled down to: enough for the canvas, and quick to load.
const IMAGE_CANVAS_SIDE: u32 = 1024;

/// Whether the file's name says PNG or JPEG. For choosing what to do with a dropped file;
/// `load_image_rgba` itself goes by what is in the file.
pub fn is_supported_image(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Read a PNG or JPEG for the Paint canvas. A file that is too large, broken, or no image at
/// all is refused with a message for the person; a large photo comes back scaled down.
pub fn load_image_rgba(path: &Path) -> Result<LoadedImage, String> {
    use image::ImageDecoder;
    let shown = path.display();
    let unreadable =
        |error: &dyn std::fmt::Display| format!("{shown} is not an image Nada can read: {error}");
    let file = fs::File::open(path).map_err(|e| unreadable(&e))?;
    if file.metadata().map_err(|e| unreadable(&e))?.len() > IMAGE_FILE_BYTES {
        return Err(format!(
            "{shown} is larger than {} MB",
            IMAGE_FILE_BYTES >> 20
        ));
    }
    // The format is read from the file's first bytes, whatever its name says.
    let mut decoder = image::ImageReader::new(io::BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| unreadable(&e))?
        .into_decoder()
        .map_err(|e| unreadable(&e))?;
    let (width, height) = decoder.dimensions();
    if width.max(height) > IMAGE_SOURCE_SIDE {
        return Err(format!(
            "{shown} is {width} × {height} pixels; the most is {IMAGE_SOURCE_SIDE} on a side"
        ));
    }
    // A photo says beside its pixels which way is up.
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| unreadable(&e))?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > IMAGE_CANVAS_SIDE {
        image = image.resize(
            IMAGE_CANVAS_SIDE,
            IMAGE_CANVAS_SIDE,
            image::imageops::FilterType::Triangle,
        );
    }
    let image = image.into_rgba8();
    Ok(LoadedImage {
        name: slug(&path.file_stem().unwrap_or_default().to_string_lossy()),
        width: image.width() as usize,
        height: image.height() as usize,
        rgba: image.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder of its own for one test, removed afterwards.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let dir = env::temp_dir().join(format!(
                "nada-dialogs-test-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn arguments(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    const HOSTILE: &str = "x\"; rm -rf ~; $(reboot) `id` 'q' | &";

    #[test]
    fn choosers_get_the_title_and_paths_as_whole_arguments() {
        let start = Path::new("/music/my song's \"takes\"");
        let zenity = command(Chooser::Zenity, Pick::Folder, HOSTILE, Some(start));
        assert_eq!(zenity.get_program(), "zenity");
        assert_eq!(
            arguments(&zenity),
            [
                "--file-selection".to_owned(),
                format!("--title={HOSTILE}"),
                "--directory".into(),
                format!("--filename={}/", start.display()),
            ]
        );
        let save = command(
            Chooser::Zenity,
            Pick::SaveWav,
            "Export mix",
            Some(Path::new("/music/mix.wav")),
        );
        assert_eq!(
            arguments(&save),
            [
                "--file-selection",
                "--title=Export mix",
                "--save",
                "--file-filter=WAV audio | *.wav *.WAV",
                "--filename=/music/mix.wav",
            ]
        );
        let kdialog = command(Chooser::Kdialog, Pick::OpenWav, HOSTILE, None);
        assert_eq!(kdialog.get_program(), "kdialog");
        assert_eq!(
            arguments(&kdialog),
            [
                "--title",
                HOSTILE,
                "--getopenfilename",
                ".",
                "WAV audio (*.wav *.WAV)"
            ]
        );
        assert_eq!(
            arguments(&command(
                Chooser::Kdialog,
                Pick::Folder,
                "Open",
                Some(start)
            )),
            [
                "--title",
                "Open",
                "--getexistingdirectory",
                &start.display().to_string()
            ]
        );
    }

    #[test]
    fn scripted_choosers_never_have_the_title_or_a_path_in_their_script() {
        let suggested = Path::new("/music/it's \"mine\"/mix $(x).wav");
        let mac = command(Chooser::Osascript, Pick::SaveWav, HOSTILE, Some(suggested));
        let args = arguments(&mac);
        assert_eq!(mac.get_program(), "osascript");
        assert_eq!(args[0], "-e");
        assert!(args[1].contains("choose file name") && args[1].contains("default location"));
        assert!(!args[1].contains("rm -rf") && !args[1].contains("mine"));
        assert_eq!(args[2..], [HOSTILE, "/music/it's \"mine\"", "mix $(x).wav"]);
        let bare = arguments(&command(Chooser::Osascript, Pick::Folder, "Open", None));
        assert!(bare[1].contains("choose folder") && !bare[1].contains("default location"));

        for pick in [
            Pick::Folder,
            Pick::OpenWav,
            Pick::OpenImage,
            Pick::SaveWav,
            Pick::SaveMp3,
        ] {
            let windows = command(Chooser::PowerShell, pick, HOSTILE, Some(suggested));
            let args = arguments(&windows);
            assert_eq!(windows.get_program(), "powershell");
            assert_eq!(args[..3], ["-NoProfile", "-STA", "-Command"]);
            assert_eq!(args.len(), 4);
            assert!(!args[3].contains("rm -rf") && !args[3].contains("mine"));
            assert!(args[3].contains(match pick {
                Pick::Folder => "FolderBrowserDialog",
                Pick::OpenWav | Pick::OpenImage => "OpenFileDialog",
                Pick::SaveWav | Pick::SaveMp3 => "SaveFileDialog",
            }));
            let title = windows
                .get_envs()
                .find(|(name, _)| *name == "NADA_DIALOG_TITLE")
                .and_then(|(_, value)| value);
            assert_eq!(title, Some(HOSTILE.as_ref()));
        }
    }

    #[test]
    fn the_image_chooser_lists_png_and_jpeg_and_runs_nothing_as_code() {
        let start = Path::new("/pictures/it's \"mine\" $(x)");
        let zenity = command(Chooser::Zenity, Pick::OpenImage, HOSTILE, Some(start));
        assert_eq!(zenity.get_program(), "zenity");
        assert_eq!(
            arguments(&zenity),
            [
                "--file-selection".to_owned(),
                format!("--title={HOSTILE}"),
                "--file-filter=Images | *.png *.jpg *.jpeg *.PNG *.JPG *.JPEG".into(),
                format!("--filename={}/", start.display()),
            ]
        );
        let kdialog = command(Chooser::Kdialog, Pick::OpenImage, HOSTILE, Some(start));
        assert_eq!(kdialog.get_program(), "kdialog");
        assert_eq!(
            arguments(&kdialog),
            [
                "--title",
                HOSTILE,
                "--getopenfilename",
                &start.display().to_string(),
                "Images (*.png *.jpg *.jpeg *.PNG *.JPG *.JPEG)"
            ]
        );

        let mac = command(Chooser::Osascript, Pick::OpenImage, HOSTILE, Some(start));
        let args = arguments(&mac);
        assert_eq!(mac.get_program(), "osascript");
        assert_eq!(args[0], "-e");
        assert!(args[1].contains("choose file with prompt (item 1 of argv)"));
        assert!(args[1].contains("of type {\"png\", \"jpg\", \"jpeg\"}"));
        assert!(args[1].contains("default location (POSIX file (item 2 of argv))"));
        assert!(!args[1].contains("rm -rf") && !args[1].contains("mine"));
        assert_eq!(args[2], HOSTILE);
        assert_eq!(args[3], start.display().to_string());

        let windows = command(Chooser::PowerShell, Pick::OpenImage, HOSTILE, Some(start));
        let args = arguments(&windows);
        assert_eq!(args.len(), 4);
        assert!(args[3].contains("OpenFileDialog"));
        assert!(args[3].contains("$d.Filter = 'Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg';"));
        assert!(!args[3].contains("rm -rf") && !args[3].contains("mine"));
        let sent = |wanted: &str| {
            windows
                .get_envs()
                .find(|(name, _)| *name == wanted)
                .and_then(|(_, value)| value.map(|value| value.to_owned()))
        };
        assert_eq!(sent("NADA_DIALOG_TITLE"), Some(HOSTILE.into()));
        assert_eq!(sent("NADA_DIALOG_FOLDER"), Some(start.into()));
    }

    #[test]
    fn without_a_display_or_a_chooser_there_is_no_dialog() {
        assert_eq!(desktop_chooser(false, |_| true), None);
        assert_eq!(desktop_chooser(true, |_| false), None);
        assert_eq!(desktop_chooser(true, |_| true), Some(Chooser::Zenity));
        assert_eq!(
            desktop_chooser(true, |program| program == "kdialog"),
            Some(Chooser::Kdialog)
        );
        let missing = run(Command::new("nada-no-such-chooser"), Pick::Folder, || {});
        assert_eq!(missing.err().as_deref(), Some(NO_DIALOG));
    }

    #[test]
    fn a_chooser_answer_is_one_path_without_its_line_ending() {
        assert_eq!(
            chosen(b"/music/my mix.wav\n"),
            Some("/music/my mix.wav".into())
        );
        assert_eq!(
            chosen(b"C:\\Music\\mix.wav\r\n"),
            Some("C:\\Music\\mix.wav".into())
        );
        assert_eq!(chosen(b"\n"), None);
        assert_eq!(chosen(b""), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_job_delivers_the_choice_off_the_ui_thread() {
        let wait = |job: FileDialogJob| {
            for _ in 0..500 {
                if let Some(choice) = job.poll() {
                    return choice;
                }
                thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the chooser never answered");
        };
        let answer = |script: &str, pick| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let (send, woke) = mpsc::channel();
            let job = run(command, pick, move || send.send(()).unwrap()).unwrap();
            let choice = wait(job);
            woke.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            choice
        };
        assert_eq!(
            answer("echo '/music/take one.wav'", Pick::OpenWav),
            Some("/music/take one.wav".into())
        );
        assert_eq!(
            answer("echo /music/mix", Pick::SaveWav),
            Some("/music/mix.wav".into())
        );
        assert_eq!(
            answer("echo /music/mix.WAV", Pick::SaveWav),
            Some("/music/mix.WAV".into())
        );
        // A cancel: the chooser exits unsuccessfully, whatever it printed.
        assert_eq!(answer("echo /music/mix.wav; exit 1", Pick::SaveWav), None);
    }

    #[test]
    fn a_mix_path_and_a_stems_folder_name_each_other() {
        assert_eq!(retarget("/music/song/mix.wav", true), "/music/song/mix");
        assert_eq!(retarget("/music/song/mix", false), "/music/song/mix.wav");
        assert_eq!(retarget("/music/my.song/", false), "/music/my.song.wav");
        assert_eq!(
            retarget("/music/song/mix.WAV", false),
            "/music/song/mix.WAV"
        );
        assert_eq!(retarget("/music/stems", true), "/music/stems");
        assert_eq!(retarget("  ", false), "");
        // Toggling between WAV and 320 kbps MP3 switches extensions cleanly.
        assert_eq!(
            retarget_for_format("/music/song/mix.wav", false, true),
            "/music/song/mix.mp3"
        );
        assert_eq!(
            retarget_for_format("/music/song/mix.mp3", false, false),
            "/music/song/mix.wav"
        );
        assert_eq!(
            retarget_for_format("/music/song/mix.mp3", true, true),
            "/music/song/mix"
        );
        assert_eq!(
            retarget_for_format("/music/song/mix", false, true),
            "/music/song/mix.mp3"
        );
    }

    #[test]
    fn export_settings_say_what_was_chosen() {
        let scratch = Scratch::new();
        let mut state = ExportDialogState::new(&scratch.0);
        assert_eq!(
            state.settings(),
            ExportSettings {
                path: scratch.0.join("mix.wav"),
                unnamed_default: Some((scratch.0.clone(), "mix.wav".into())),
                scope: ExportScope::FullPiece,
                format: ExportFormat::Float32,
                sample_rate: 48_000,
                tail_seconds: None,
                normalize_dbtp: None,
            }
        );
        // If `mix.wav` already exists when reopening Export, the untouched default advances to
        // `mix-2.wav` and keeps `unnamed_default` set so it never overwrites `mix.wav`.
        fs::write(scratch.0.join("mix.wav"), b"first-mix").unwrap();
        let second = ExportDialogState::new(&scratch.0);
        let second_settings = second.settings();
        assert_eq!(second_settings.path, scratch.0.join("mix-2.wav"));
        assert_eq!(
            second_settings.unnamed_default,
            Some((scratch.0.clone(), "mix.wav".into()))
        );

        state.fixed_tail = true;
        state.tail_seconds = 3.5;
        state.normalize_dbtp = Some(-1.);
        state.format = ExportFormat::Pcm16;
        state.path = "  /out/a.wav ".into();
        let settings = state.settings();
        assert_eq!(settings.path, Path::new("/out/a.wav"));
        assert_eq!(settings.unnamed_default, None);
        assert_eq!(settings.tail_seconds, Some(3.5));
        assert_eq!(settings.normalize_dbtp, Some(-1.));
    }

    /// Draw the dialog headless over a few frames and return what the last frame said.
    fn show(state: &mut ExportDialogState, range: bool, frames: usize) -> ExportDialogAction {
        let ctx = egui::Context::default();
        let mut result = ExportDialogAction::None;
        for _ in 0..frames {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                result = draw_export_dialog(ui.ctx(), state, range);
            });
            output.textures_delta.clear();
        }
        result
    }

    #[test]
    fn the_export_dialog_draws_in_every_state() {
        let mut state = ExportDialogState::new(Path::new("/music/song"));
        state.scope = ExportScope::Range;
        assert_eq!(show(&mut state, false, 3), ExportDialogAction::None);
        assert_eq!(state.scope, ExportScope::FullPiece);
        state.scope = ExportScope::Range;
        show(&mut state, true, 2);
        assert_eq!(state.scope, ExportScope::Range);
        state.scope = ExportScope::Stems;
        state.fixed_tail = true;
        state.progress = Some(0.4);
        state.error = Some("Disk full".into());
        assert_eq!(show(&mut state, true, 3), ExportDialogAction::None);
    }

    const OTHER: &str = "# my keys\nSTABILITY_API_KEY = \"old-stability\" # the audio one\nLYRIA_MODEL = \"lyria-2\"\n\n[extra]\nlimit = 3 # keep\n";

    #[test]
    fn saving_keys_leaves_everything_else_in_the_file_alone() {
        let scratch = Scratch::new();
        let path = scratch.0.join("config").join("keys.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, OTHER).unwrap();
        let saved = save_keys(
            &path,
            &[
                ("ANTHROPIC_API_KEY", "  sk-ant-new\n"),
                ("STABILITY_API_KEY", "sk-stab-new"),
                ("ELEVENLABS_API_KEY", ""),
                ("FAL_KEY", "   "),
            ],
        );
        assert_eq!(saved, Ok(2));
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with("# my keys\nSTABILITY_API_KEY = \"sk-stab-new\" # the audio one\n")
        );
        assert!(text.contains("LYRIA_MODEL = \"lyria-2\"\n"));
        assert!(text.contains("[extra]\nlimit = 3 # keep\n"));
        assert!(!text.contains("old-stability"));
        assert!(!text.contains("ELEVENLABS") && !text.contains("FAL_KEY"));
        let file: DocumentMut = text.parse().unwrap();
        assert_eq!(file["ANTHROPIC_API_KEY"].as_str(), Some("sk-ant-new"));
        assert_eq!(file["extra"]["limit"].as_integer(), Some(3));
        assert!(!scratch.0.join("config").join("keys.toml.new").exists());

        // Saving again with that field empty keeps the key that is there.
        assert_eq!(
            save_keys(&path, &[("ANTHROPIC_API_KEY", ""), ("FAL_KEY", "fal-1")]),
            Ok(1)
        );
        let file: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(file["ANTHROPIC_API_KEY"].as_str(), Some("sk-ant-new"));
        assert_eq!(file["FAL_KEY"].as_str(), Some("fal-1"));
        assert_eq!(file["STABILITY_API_KEY"].as_str(), Some("sk-stab-new"));
    }

    #[test]
    fn nothing_pasted_writes_nothing() {
        let scratch = Scratch::new();
        let path = scratch.0.join("keys.toml");
        assert_eq!(
            save_keys(&path, &[("FAL_KEY", ""), ("OPENAI_API_KEY", " ")]),
            Ok(0)
        );
        assert!(!path.exists());
    }

    #[test]
    fn a_first_save_makes_the_folder_and_a_private_file() {
        let scratch = Scratch::new();
        let path = scratch.0.join("deep").join("nada").join("keys.toml");
        assert_eq!(save_keys(&path, &[("OPENAI_API_KEY", "sk-open")]), Ok(1));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "OPENAI_API_KEY = \"sk-open\"\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // A file that was readable by others becomes private when keys are saved into it.
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(save_keys(&path, &[("FAL_KEY", "fal-2")]), Ok(1));
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_bad_key_or_a_broken_file_is_refused_without_quoting_secrets() {
        let scratch = Scratch::new();
        let path = scratch.0.join("keys.toml");
        let error = save_keys(&path, &[("FAL_KEY", "two words-secret")]).unwrap_err();
        assert!(error.contains("FAL_KEY") && !error.contains("secret"));
        assert!(!path.exists());

        fs::write(&path, "STABILITY_API_KEY = \"sk-broken-secret\n").unwrap();
        let error = save_keys(&path, &[("FAL_KEY", "fal-3")]).unwrap_err();
        assert!(error.contains("not valid TOML") && !error.contains("secret"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "STABILITY_API_KEY = \"sk-broken-secret\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_keys_file_stays_a_link() {
        let scratch = Scratch::new();
        let real = scratch.0.join("dotfiles-keys.toml");
        let link = scratch.0.join("keys.toml");
        fs::write(&real, "# linked\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(save_keys(&link, &[("FAL_KEY", "fal-4")]), Ok(1));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let text = fs::read_to_string(&real).unwrap();
        assert!(text.contains("# linked\n") && text.contains("FAL_KEY = \"fal-4\"\n"));
    }

    #[test]
    fn status_says_where_each_key_comes_from() {
        let scratch = Scratch::new();
        let path = scratch.0.join("keys.toml");
        fs::write(
            &path,
            "OPENAI_API_KEY = \"sk-file\"\nSTABILITY_API_KEY = \"sk-file-too\"\nFAL_KEY = \"\"\nGEMINI_API_KEY = 7\n",
        )
        .unwrap();
        let environment = |name: &str| match name {
            "ANTHROPIC_API_KEY" | "STABILITY_API_KEY" => Some("sk-env".to_owned()),
            "ELEVENLABS_API_KEY" => Some("  ".to_owned()),
            _ => None,
        };
        assert_eq!(
            key_statuses(Some(&path), environment),
            [
                KeyStatus::Environment,
                KeyStatus::Missing,
                KeyStatus::File,
                KeyStatus::Environment,
                KeyStatus::Missing,
                KeyStatus::Missing,
            ]
        );
        assert_eq!(key_statuses(None, |_| None), [KeyStatus::Missing; 6]);
        assert_eq!(
            key_statuses(Some(&scratch.0.join("absent.toml")), |_| None),
            [KeyStatus::Missing; 6]
        );
        assert_eq!(KeyStatus::Environment.text(), "Configured (env)");
        assert_eq!(KeyStatus::File.text(), "Configured (keys.toml)");
        assert_eq!(KeyStatus::Missing.text(), "Missing");
    }

    #[test]
    fn the_key_editor_saves_what_was_pasted_and_forgets_it() {
        let scratch = Scratch::new();
        let path = scratch.0.join("keys.toml");
        let mut state = ApiKeysPanelState::at(Some(path.clone()));
        assert!(!state.save());
        assert_eq!(
            state.note,
            Some(Ok("Nothing to save. Paste a key first.".into()))
        );
        state.entered[5] = "fal-pasted".into();
        state.shown[5] = true;
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(!draw_api_keys_section(ui, &mut state));
            });
            output.textures_delta.clear();
        }
        assert!(state.save());
        assert_eq!(state.note, Some(Ok("Saved 1 key".into())));
        assert!(state.entered.iter().all(String::is_empty));
        assert_eq!(state.shown, [false; 6]);
        // FAL_KEY may also be set where the tests run; either way it is no longer missing.
        assert_ne!(state.status()[5], KeyStatus::Missing);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "FAL_KEY = \"fal-pasted\"\n"
        );
    }

    fn write_wav(path: &Path, frames: u32) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames * 2 {
            wav.write_sample((i % 100) as i16).unwrap();
        }
        wav.finalize().unwrap();
    }

    #[test]
    fn imported_wavs_get_names_of_their_own() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("song");
        fs::create_dir_all(&dir).unwrap();
        let source = scratch.0.join("Kick Drum (Final) №2.wav");
        write_wav(&source, 24_000);
        let mut project = Project::default();

        let first = import_wav_into_project(&dir, &project, &source).unwrap();
        assert_eq!(first.name, "kick-drum-final-2");
        assert_eq!(first.sound.file, "sounds/kick-drum-final-2.wav");
        assert_eq!(first.seconds, 0.5);
        assert_eq!(
            fs::read(dir.join(&first.sound.file)).unwrap(),
            fs::read(&source).unwrap()
        );
        project.sounds.insert(first.name, first.sound);

        // The same file again, and a name the project uses without a file of that name.
        let second = import_wav_into_project(&dir, &project, &source).unwrap();
        assert_eq!(second.sound.file, "sounds/kick-drum-final-2-2.wav");
        project
            .sounds
            .insert("kick-drum-final-2-3".into(), Sound::default());
        let third = import_wav_into_project(&dir, &project, &source).unwrap();
        assert_eq!(third.name, "kick-drum-final-2-4");
        assert!(dir.join("sounds/kick-drum-final-2-4.wav").is_file());
        assert!(source.is_file());
    }

    #[test]
    fn names_fit_the_project_file() {
        assert_eq!(slug("Kick Drum (Final) №2"), "kick-drum-final-2");
        assert_eq!(slug("__init__"), "__init__");
        assert_eq!(slug("  --çà--  "), "sound");
        assert_eq!(slug("ünïcode.take"), "n-code-take");
        assert_eq!(slug(&"a".repeat(80)).len(), 48);
    }

    #[test]
    fn a_file_that_is_not_audio_never_lands_in_the_project() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("song");
        fs::create_dir_all(&dir).unwrap();
        let project = Project::default();
        let fake = scratch.0.join("notes.wav");
        fs::write(&fake, "not audio at all").unwrap();
        let empty = scratch.0.join("empty.wav");
        write_wav(&empty, 0);
        for source in [&fake, &empty, &scratch.0.join("absent.wav")] {
            assert!(import_wav_into_project(&dir, &project, source).is_err());
        }
        assert!(
            !dir.join("sounds").exists()
                || fs::read_dir(dir.join("sounds")).unwrap().next().is_none()
        );
    }

    /// A picture with a different colour in every corner, so a turn or a flip shows.
    fn picture(width: u32, height: u32) -> image::RgbaImage {
        image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([
                (x * 255 / width.max(2).saturating_sub(1)) as u8,
                (y * 255 / height.max(2).saturating_sub(1)) as u8,
                90,
                255,
            ])
        })
    }

    fn write_jpeg(path: &Path, picture: &image::RgbaImage, exif: Option<Vec<u8>>) {
        use image::ImageEncoder;
        let rgb = image::DynamicImage::ImageRgba8(picture.clone()).into_rgb8();
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(fs::File::create(path).unwrap(), 95);
        if let Some(exif) = exif {
            encoder.set_exif_metadata(exif).unwrap();
        }
        encoder
            .write_image(
                &rgb,
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
    }

    #[test]
    fn a_png_and_a_jpeg_load_as_rgba_with_a_name_from_the_file() {
        let scratch = Scratch::new();
        let mut drawn = picture(40, 24);
        drawn.put_pixel(3, 2, image::Rgba([10, 200, 30, 0]));
        drawn.put_pixel(4, 2, image::Rgba([250, 20, 30, 128]));
        let png = scratch.0.join("Sunset Over Sea (1).PNG");
        drawn.save(&png).unwrap();
        let loaded = load_image_rgba(&png).unwrap();
        assert_eq!(loaded.name, "sunset-over-sea-1");
        assert_eq!((loaded.width, loaded.height), (40, 24));
        // Small pictures are left exactly as they are, alpha and all.
        assert_eq!(loaded.rgba, drawn.as_raw().as_slice());

        let jpeg = scratch.0.join("holiday.jpeg");
        write_jpeg(&jpeg, &picture(40, 24), None);
        let loaded = load_image_rgba(&jpeg).unwrap();
        assert_eq!(loaded.name, "holiday");
        assert_eq!((loaded.width, loaded.height), (40, 24));
        assert_eq!(loaded.rgba.len(), 40 * 24 * 4);
        let corner = |x: usize, y: usize| &loaded.rgba[(y * 40 + x) * 4..][..4];
        let near = |pixel: &[u8], wanted: [u8; 4]| {
            pixel
                .iter()
                .zip(wanted)
                .all(|(got, want)| got.abs_diff(want) <= 24)
        };
        assert!(near(corner(0, 0), [0, 0, 90, 255]));
        assert!(near(corner(39, 0), [255, 0, 90, 255]));
        assert!(near(corner(0, 23), [0, 255, 90, 255]));

        // What is in the file decides, not what it is called.
        let misnamed = scratch.0.join("really-a-png.jpg");
        fs::copy(&png, &misnamed).unwrap();
        assert_eq!(
            load_image_rgba(&misnamed).unwrap().rgba,
            drawn.as_raw().as_slice()
        );

        for name in ["a.png", "b.JPG", "c.Jpeg", "/pictures/d.e.PNG"] {
            assert!(is_supported_image(Path::new(name)), "{name}");
        }
        for name in ["a.wav", "png", "b.png.txt", "c.gif", "jpeg/d"] {
            assert!(!is_supported_image(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_large_picture_is_scaled_down_to_the_canvas() {
        let scratch = Scratch::new();
        for (name, (width, height), fitted) in [
            ("wide.png", (2048, 1000), (1024, 500)),
            ("tall.jpg", (300, 3000), (102, 1024)),
            ("sliver.png", (4000, 2), (1024, 1)),
            ("exact.png", (1024, 700), (1024, 700)),
        ] {
            let path = scratch.0.join(name);
            if name.ends_with(".jpg") {
                write_jpeg(&path, &picture(width, height), None);
            } else {
                picture(width, height).save(&path).unwrap();
            }
            let loaded = load_image_rgba(&path).unwrap();
            assert_eq!((loaded.width, loaded.height), fitted, "{name}");
            assert_eq!(loaded.rgba.len(), fitted.0 * fitted.1 * 4, "{name}");
            // Still the same picture: red grows to the right, green grows downwards.
            let at = |x: usize, y: usize| &loaded.rgba[(y * fitted.0 + x) * 4..][..4];
            assert!(at(0, 0)[0] < 40 && at(fitted.0 - 1, 0)[0] > 215, "{name}");
            if fitted.1 > 1 {
                assert!(at(0, 0)[1] < 40 && at(0, fitted.1 - 1)[1] > 215, "{name}");
            }
            assert_eq!(at(fitted.0 / 2, fitted.1 / 2)[3], 255, "{name}");
        }
    }

    #[test]
    fn a_photo_held_upright_loads_upright() {
        let scratch = Scratch::new();
        let path = scratch.0.join("portrait.jpg");
        // Exif, little-endian: one entry, Orientation (0x0112) = 6, turn a quarter clockwise.
        let exif = [
            b"II*\0".as_slice(),
            &8_u32.to_le_bytes(),
            &1_u16.to_le_bytes(),
            &0x0112_u16.to_le_bytes(),
            &3_u16.to_le_bytes(),
            &1_u32.to_le_bytes(),
            &6_u32.to_le_bytes(),
            &0_u32.to_le_bytes(),
        ]
        .concat();
        write_jpeg(&path, &picture(48, 32), Some(exif));
        let loaded = load_image_rgba(&path).unwrap();
        assert_eq!((loaded.width, loaded.height), (32, 48));
        // The stored top-left corner (dark) is now top-right; stored bottom-left (green) is top-left.
        let at = |x: usize, y: usize| &loaded.rgba[(y * 32 + x) * 4..][..4];
        assert!(at(31, 0)[0] < 40 && at(31, 0)[1] < 40);
        assert!(at(0, 0)[0] < 40 && at(0, 0)[1] > 215);
        assert!(at(31, 47)[0] > 215 && at(31, 47)[1] < 40);
    }

    #[test]
    fn what_is_not_a_picture_nada_can_take_is_refused() {
        let scratch = Scratch::new();
        let text = scratch.0.join("notes.png");
        fs::write(&text, "not a picture at all").unwrap();
        let whole = scratch.0.join("whole.png");
        picture(64, 64).save(&whole).unwrap();
        let cut = scratch.0.join("cut.png");
        let bytes = fs::read(&whole).unwrap();
        fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        let empty = scratch.0.join("empty.jpg");
        fs::write(&empty, "").unwrap();
        for path in [
            &text,
            &cut,
            &empty,
            &scratch.0.join("absent.png"),
            &scratch.0,
        ] {
            let error = load_image_rgba(path).unwrap_err();
            assert!(error.contains("is not an image Nada can read"), "{error}");
        }

        // Too many bytes: refused before anything is decoded, even with a picture at the front.
        let heavy = scratch.0.join("heavy.png");
        fs::copy(&whole, &heavy).unwrap();
        let file = fs::OpenOptions::new().write(true).open(&heavy).unwrap();
        file.set_len(IMAGE_FILE_BYTES + 1).unwrap();
        drop(file);
        let error = load_image_rgba(&heavy).unwrap_err();
        assert!(error.ends_with("is larger than 32 MB"), "{error}");
        // At the limit it loads: a PNG ends at its last chunk, whatever follows it.
        let file = fs::OpenOptions::new().write(true).open(&heavy).unwrap();
        file.set_len(IMAGE_FILE_BYTES).unwrap();
        drop(file);
        let loaded = load_image_rgba(&heavy).unwrap();
        assert_eq!((loaded.width, loaded.height), (64, 64));

        // Too many pixels: refused on the header alone.
        let vast = scratch.0.join("vast.png");
        image::GrayImage::new(IMAGE_SOURCE_SIDE + 1, 1)
            .save(&vast)
            .unwrap();
        let error = load_image_rgba(&vast).unwrap_err();
        assert!(error.contains("8193 × 1 pixels"), "{error}");
        let widest = scratch.0.join("widest.png");
        image::GrayImage::new(IMAGE_SOURCE_SIDE, 1)
            .save(&widest)
            .unwrap();
        let loaded = load_image_rgba(&widest).unwrap();
        assert_eq!((loaded.width, loaded.height), (1024, 1));
    }

    #[test]
    fn a_painted_sound_lands_whole_under_a_name_of_its_own() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("song");
        fs::create_dir_all(&dir).unwrap();
        let mut project = Project::default();
        let frames: Vec<nada_core::Frame> = (0..12_000)
            .map(|i| {
                let t = i as f32 / 48_000.;
                [
                    (t * 440. * std::f32::consts::TAU).sin() * 0.5,
                    (t * 660. * std::f32::consts::TAU).sin() * 1.5,
                ]
            })
            .collect();

        let first = save_painted_wav_into_project(
            &dir,
            &project,
            "Sunset Over Sea",
            &frames,
            Some("  image: sunset.jpg, 8 s, warm  "),
        )
        .unwrap();
        assert_eq!(first.name, "sunset-over-sea");
        assert_eq!(first.seconds, 0.25);
        assert_eq!(
            first.sound,
            Sound {
                file: "sounds/sunset-over-sea.wav".into(),
                prompt: Some("image: sunset.jpg, 8 s, warm".into()),
                provider: Some("Nada".into()),
                model: Some("paint".into()),
                ..Sound::default()
            }
        );
        let mut wav = hound::WavReader::open(dir.join(&first.sound.file)).unwrap();
        assert_eq!(
            wav.spec(),
            hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            }
        );
        // Float all the way: nothing is clipped or rounded on the way to disk.
        let samples: Vec<f32> = wav.samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(samples, frames.as_flattened());
        project.sounds.insert(first.name, first.sound);

        // The same name again, a name only the project has, and a name only a file has.
        let second =
            save_painted_wav_into_project(&dir, &project, "Sunset Over Sea", &frames, None)
                .unwrap();
        assert_eq!(second.sound.file, "sounds/sunset-over-sea-2.wav");
        assert_eq!(second.sound.prompt, None);
        project
            .sounds
            .insert("sunset-over-sea-3".into(), Sound::default());
        fs::write(dir.join("sounds/sunset-over-sea-4.wav"), "kept").unwrap();
        let third =
            save_painted_wav_into_project(&dir, &project, "sunset over sea", &frames, Some(" "))
                .unwrap();
        assert_eq!(third.name, "sunset-over-sea-5");
        assert_eq!(third.sound.prompt, None);
        assert_eq!(
            fs::read(dir.join("sounds/sunset-over-sea-4.wav")).unwrap(),
            b"kept"
        );
        assert_eq!(
            save_painted_wav_into_project(&dir, &project, "", &frames, None)
                .unwrap()
                .name,
            "sound"
        );

        // Nothing but the four sounds and the file that was there: no drafts left behind.
        let mut files: Vec<String> = fs::read_dir(dir.join("sounds"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "sound.wav",
                "sunset-over-sea-2.wav",
                "sunset-over-sea-4.wav",
                "sunset-over-sea-5.wav",
                "sunset-over-sea.wav",
            ]
        );
    }

    #[test]
    fn a_painted_sound_that_is_empty_or_broken_never_lands_in_the_project() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("song");
        fs::create_dir_all(&dir).unwrap();
        let project = Project::default();
        for frames in [vec![], vec![[0.1, f32::NAN]], vec![[f32::INFINITY, 0.]]] {
            let error =
                save_painted_wav_into_project(&dir, &project, "paint", &frames, None).unwrap_err();
            assert!(
                error.starts_with("The painted sound cannot be saved"),
                "{error}"
            );
        }
        assert!(!dir.join("sounds").exists());
    }
}
