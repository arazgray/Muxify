#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod media;
mod preview;
mod subtitle;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender, TryRecvError},
};
use std::thread;

use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Ui, Vec2};
use media::{
    Addition, Container, Export, SavedMovie, Stamp, Stream, Track, TrackExport, TrackFormat,
    TrackMetadata,
};
use preview::Preview;
use rfd::FileDialog;
use subtitle::{Direction, Edits};

const BG: Color32 = Color32::from_rgb(16, 19, 25);
const PANEL: Color32 = Color32::from_rgb(25, 30, 39);
const ROW: Color32 = Color32::from_rgb(33, 40, 51);
const TEXT: Color32 = Color32::from_rgb(237, 241, 248);
const MUTED: Color32 = Color32::from_rgb(165, 178, 195);
const ACCENT: Color32 = Color32::from_rgb(113, 228, 193);
const WARNING: Color32 = Color32::from_rgb(245, 188, 124);

fn main() -> eframe::Result {
    let icon = Arc::new(app_icon());
    eframe::run_native(
        "Muxify",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([820.0, 700.0])
                .with_min_inner_size([520.0, 420.0])
                .with_app_id("com.arazgray.muxify")
                .with_icon(Arc::clone(&icon)),
            ..Default::default()
        },
        Box::new(move |cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.spacing.item_spacing = Vec2::new(10.0, 9.0);
            style.spacing.button_padding = Vec2::new(12.0, 7.0);
            style.visuals.window_fill = PANEL;
            style.visuals.panel_fill = BG;
            style.visuals.override_text_color = Some(TEXT);
            style.visuals.selection.bg_fill = Color32::from_rgb(46, 109, 94);
            style.visuals.selection.stroke.color = ACCENT;
            cc.egui_ctx.set_style(style);
            let logo = cc.egui_ctx.load_texture(
                "muxify",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                ),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(App {
                logo: Some(logo),
                ..App::default()
            }))
        }),
    )
}

fn app_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/muxify.png");
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .expect("decode bundled icon");
    let mut rgba = vec![0; reader.output_buffer_size().expect("bundled icon size")];
    let frame = reader.next_frame(&mut rgba).expect("read bundled icon");
    egui::IconData {
        rgba,
        width: frame.width,
        height: frame.height,
    }
}

#[derive(Default)]
struct App {
    logo: Option<egui::TextureHandle>,
    movie: Option<Movie>,
    audio: Vec<AudioFile>,
    subs: Vec<SubtitleFile>,
    task: Option<Task>,
    notice: Option<(bool, String)>,
    confirm_save: bool,
    about: bool,
    preview: Option<(SubtitleTarget, Preview)>,
}

struct Movie {
    info: SavedMovie,
    container: Container,
    tracks: Vec<EditableTrack>,
}

impl Movie {
    fn new(mut info: SavedMovie) -> Result<Self, String> {
        let container = info.probe.format.container(&info.path).ok_or(
            "Same-format saving isn’t supported for this movie. Open an MKV, MP4, MOV, WebM, AVI or MPEG-TS file.",
        )?;
        if !info.probe.streams.iter().any(Stream::is_picture) {
            return Err("That file doesn’t contain a movie video track.".into());
        }
        let tracks = std::mem::take(&mut info.probe.streams)
            .into_iter()
            .map(EditableTrack::new)
            .collect();
        Ok(Self {
            info,
            container,
            tracks,
        })
    }
}

struct EditableTrack {
    stream: Stream,
    title: String,
    removed: bool,
    edits: Edits,
    playback: Playback,
}

impl EditableTrack {
    fn new(stream: Stream) -> Self {
        Self {
            title: stream.player_title().into(),
            playback: Playback {
                language: track_language(&stream).into(),
                default: stream.flag("default"),
                forced: stream.flag("forced"),
            },
            stream,
            removed: false,
            edits: Edits::default(),
        }
    }

    fn selection(&self) -> Option<Track> {
        (!self.removed).then(|| Track {
            index: self.stream.index,
            metadata: self.metadata(),
            subtitle_edit: (self.edits != Edits::default())
                .then(|| self.stream.subtitle_edit(self.edits)),
        })
    }

    fn metadata(&self) -> TrackMetadata {
        let code = self.playback.language.trim();
        TrackMetadata {
            title: (self.title.trim() != self.stream.player_title())
                .then(|| self.title.trim().into()),
            language: (!code.eq_ignore_ascii_case(track_language(&self.stream)))
                .then(|| code.into()),
            default: (self.playback.default != self.stream.flag("default"))
                .then_some(self.playback.default),
            forced: (self.playback.forced != self.stream.flag("forced"))
                .then_some(self.playback.forced),
        }
    }

    fn extract(&self, path: &Path, stamp: Option<Stamp>) -> TrackExport {
        let mut metadata = self.metadata();
        metadata.title = Some(self.title.trim().into());
        TrackExport {
            path: path.to_owned(),
            stream: Some(self.stream.index),
            stamp,
            format: self.stream.track_format(),
            metadata,
            edits: self.edits,
        }
    }
}

struct AudioFile {
    path: PathBuf,
    tracks: Vec<EditableTrack>,
}

struct SubtitleFile {
    path: PathBuf,
    edits: Edits,
    title: String,
    removed: bool,
    playback: Playback,
}

impl SubtitleFile {
    fn metadata(&self) -> TrackMetadata {
        TrackMetadata {
            title: Some(self.title.trim().into()),
            language: (!self.playback.language.trim().is_empty())
                .then(|| self.playback.language.trim().into()),
            default: self.playback.default.then_some(true),
            forced: self.playback.forced.then_some(true),
        }
    }
}

#[derive(Default)]
struct Playback {
    language: String,
    default: bool,
    forced: bool,
}

fn track_language(stream: &Stream) -> &str {
    stream
        .tag("language")
        .filter(|tag| !tag.eq_ignore_ascii_case("und"))
        .unwrap_or_default()
}

struct Task {
    message: &'static str,
    duration: Option<f64>,
    progress: Option<f64>,
    rx: Receiver<Event>,
}

enum Event {
    Position(f64),
    Done(Result<Done, String>),
}

enum Done {
    Movie(Movie, bool),
    Audio(AudioFile),
    Saved(PathBuf),
    Cues(SubtitleTarget, Vec<String>, bool, Edits),
}

#[derive(Clone, Copy)]
enum SubtitleTarget {
    Embedded(u32),
    Added(usize),
}

enum RowAction {
    Export,
    Preview,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        egui::TopBottomPanel::top("header")
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| self.header(ui));
        egui::TopBottomPanel::bottom("export")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(24, 14)),
            )
            .show(ctx, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(24, 8)))
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(self.task.is_none(), |ui| {
                            self.movie_panel(ui);
                            if self.movie.is_some() {
                                ui.add_space(4.0);
                                self.track_panel(ui, "Audio tracks", true);
                                ui.add_space(4.0);
                                self.track_panel(ui, "Subtitles", false);
                            }
                        });
                    });
            });
        if self.confirm_save {
            self.confirm_replace(ctx);
        }
        if self.about {
            self.about_panel(ctx);
        }
        if self.preview.is_some() {
            self.preview_panel(ctx);
        }
    }
}

impl App {
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.image((logo.id(), Vec2::splat(29.0)));
            }
            ui.label(RichText::new("Muxify").size(20.0).strong().color(ACCENT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("About").clicked() {
                    self.about = true;
                }
            });
        });
        ui.label(RichText::new("Movie track editor").size(30.0).strong());
        ui.label(muted(
            "Add or remove audio and subtitles. Keep the original video and audio quality.",
        ));
    }

    fn about_panel(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("about muxify")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.horizontal(|ui| {
                if let Some(logo) = &self.logo {
                    ui.image((logo.id(), Vec2::splat(48.0)));
                }
                ui.heading(concat!("Muxify ", env!("CARGO_PKG_VERSION")));
            });
            ui.label(concat!("By ", env!("CARGO_PKG_AUTHORS")));
            ui.hyperlink_to(env!("CARGO_PKG_HOMEPAGE"), env!("CARGO_PKG_HOMEPAGE"));
            ui.hyperlink_to(
                concat!(env!("CARGO_PKG_LICENSE"), " License"),
                "https://github.com/arazgray/Muxify/blob/main/LICENSE",
            );
            close = ui.button("Close").clicked();
        });
        if close || modal.should_close() {
            self.about = false;
        }
    }

    fn preview_panel(&mut self, ctx: &egui::Context) {
        let (target, preview) = self.preview.as_mut().expect("preview opened");
        let mut apply = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("subtitle-preview")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 56.0).clamp(380.0, 670.0));
            ui.heading("Subtitle direction preview");
            ui.label(muted(
                "Compare one cue from this track. Player styling and placement may differ.",
            ));
            subtitle_controls(ui, &mut preview.edits, TrackFormat::SubRip, false);
            preview.show(ui, BG);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(preview.multiple(), egui::Button::new("Another cue"))
                    .clicked()
                {
                    preview.another();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    apply = ui
                        .add(
                            egui::Button::new(RichText::new("Apply").color(BG).strong())
                                .fill(ACCENT),
                        )
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        });
        if apply {
            let edits = preview.edits;
            match *target {
                SubtitleTarget::Embedded(index) => {
                    if let Some(track) = self.movie.as_mut().and_then(|movie| {
                        movie
                            .tracks
                            .iter_mut()
                            .find(|track| track.stream.index == index)
                    }) {
                        track.edits = edits;
                    }
                }
                SubtitleTarget::Added(index) => {
                    if let Some(track) = self.subs.get_mut(index) {
                        track.edits = edits;
                    }
                }
            }
        }
        if apply || cancel || modal.should_close() {
            self.preview = None;
        }
    }

    fn movie_panel(&mut self, ui: &mut Ui) {
        panel().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Movie").size(17.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = if self.movie.is_some() {
                        "Change movie…"
                    } else {
                        "Open movie…"
                    };
                    if ui.button(button).clicked() {
                        self.open_movie(ui.ctx());
                    }
                });
            });
            let Some(movie) = &self.movie else {
                ui.label(muted(
                    "Open a local movie to see the audio and subtitle tracks inside it.",
                ));
                return;
            };
            filename(ui, &movie.info.path, true);
            let details = movie_details(movie);
            ui.label(muted(details));
        });
    }

    fn track_panel(&mut self, ui: &mut Ui, title: &str, audio: bool) {
        let container = self.movie.as_ref().expect("movie loaded").container;
        let mut extract = None;
        let mut preview = None;
        panel().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(17.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            audio || container.allows_srt(),
                            egui::Button::new(if audio { "Add audio…" } else { "Add SRT…" }),
                        )
                        .on_disabled_hover_text(container.subtitle_note())
                        .clicked()
                    {
                        if audio {
                            self.open_audio(ui.ctx());
                        } else {
                            self.open_subtitles();
                        }
                    }
                });
            });
            if !audio {
                ui.label(muted(container.subtitle_note()));
            }
            let kind = if audio { "audio" } else { "subtitle" };
            let movie = self.movie.as_mut().expect("movie loaded");
            let mut empty = true;
            for track in movie
                .tracks
                .iter_mut()
                .filter(|entry| entry.stream.codec_type == kind)
            {
                empty = false;
                ui.push_id(("original", track.stream.index), |ui| {
                    track_row().show(ui, |ui| match edit_track(ui, track, container) {
                        Some(RowAction::Export) => {
                            extract = Some(track.extract(&movie.info.path, Some(movie.info.stamp)))
                        }
                        Some(RowAction::Preview) => {
                            preview = Some((
                                SubtitleTarget::Embedded(track.stream.index),
                                track.extract(&movie.info.path, Some(movie.info.stamp)),
                            ))
                        }
                        None => (),
                    });
                });
            }
            if audio {
                empty &= self.audio.is_empty();
                self.added_audio(ui, container, &mut extract);
            } else {
                empty &= self.subs.is_empty();
                self.added_subtitles(ui, container, &mut extract, &mut preview);
            }
            if empty {
                ui.label(muted(if audio {
                    "No audio tracks."
                } else {
                    "No subtitles."
                }));
            }
        });
        if let Some(job) = extract {
            self.export_one(ui.ctx(), job);
        } else if let Some((target, job)) = preview {
            self.start(ui.ctx(), "Reading subtitle cues…", None, move |_| {
                let (cues, ass) = media::preview_cues(&job)?;
                Ok(Done::Cues(target, cues, ass, job.edits))
            });
        }
    }

    fn added_audio(
        &mut self,
        ui: &mut Ui,
        container: Container,
        extract: &mut Option<TrackExport>,
    ) {
        for (i, item) in self.audio.iter_mut().enumerate() {
            ui.push_id(("audio", i), |ui| {
                track_row().show(ui, |ui| {
                    file_row(ui, "ADDED AUDIO", &item.path);
                    for track in &mut item.tracks {
                        ui.push_id(track.stream.index, |ui| {
                            if matches!(edit_track(ui, track, container), Some(RowAction::Export)) {
                                *extract = Some(track.extract(&item.path, None));
                            }
                        });
                    }
                });
            });
        }
    }

    fn added_subtitles(
        &mut self,
        ui: &mut Ui,
        container: Container,
        extract: &mut Option<TrackExport>,
        preview: &mut Option<(SubtitleTarget, TrackExport)>,
    ) {
        for (i, item) in self.subs.iter_mut().enumerate() {
            ui.push_id(("srt", i), |ui| {
                track_row().show(ui, |ui| {
                    file_row(ui, "ADDED SRT", &item.path);
                    let export = title_row(ui, &mut item.title, &mut item.removed, true);
                    playback_row(ui, &mut item.playback, container, true);
                    let open_preview =
                        subtitle_controls(ui, &mut item.edits, TrackFormat::SubRip, true);
                    if export || open_preview {
                        let job = TrackExport {
                            path: item.path.clone(),
                            stream: None,
                            stamp: None,
                            format: TrackFormat::SubRip,
                            metadata: TrackMetadata::default(), // An SRT file doesn't store these tags.
                            edits: item.edits,
                        };
                        if export {
                            *extract = Some(job);
                        } else {
                            *preview = Some((SubtitleTarget::Added(i), job));
                        }
                    }
                });
            });
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        if let Some(task) = &self.task {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(task.message);
            });
            if let (Some(progress), Some(duration)) = (task.progress, task.duration) {
                ui.add(
                    egui::ProgressBar::new((progress / duration).clamp(0.0, 0.99) as f32)
                        .show_percentage(),
                );
            }
            return;
        }
        if let Some((error, message)) = &self.notice {
            let mut dismiss = false;
            ui.horizontal(|ui| {
                dismiss = ui.small_button("Dismiss").clicked();
                ui.label(
                    RichText::new(if *error { "Couldn’t finish" } else { "Done" })
                        .strong()
                        .color(if *error { WARNING } else { ACCENT }),
                );
            });
            ScrollArea::vertical()
                .max_height(96.0)
                .id_salt("notice")
                .show(ui, |ui| {
                    ui.label(message);
                });
            ui.separator();
            if dismiss {
                self.notice = None;
            }
        }
        ui.horizontal(|ui| {
            ui.label(muted(
                self.movie
                    .as_ref()
                    .map(|movie| format!("{} · Video and audio copied", movie.container.label()))
                    .unwrap_or_else(|| "No movie open".into()),
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button =
                    egui::Button::new(RichText::new("Save").color(BG).strong()).fill(ACCENT);
                if ui.add_enabled(self.movie.is_some(), button).clicked() {
                    self.confirm_save = true;
                }
                if ui
                    .add_enabled(self.movie.is_some(), egui::Button::new("Save As…"))
                    .clicked()
                {
                    self.save_as(ui.ctx());
                }
            });
        });
    }

    fn open_movie(&mut self, ctx: &egui::Context) {
        let Some(path) = FileDialog::new()
            .set_title("Open movie")
            .add_filter(
                "Movies",
                &[
                    "mkv", "mp4", "mov", "qt", "webm", "avi", "m4v", "ts", "m2ts", "mts",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        self.start(ctx, "Reading movie tracks…", None, move |_| {
            let stamp = Stamp::read(&path)?;
            let probe = media::probe(&path)?;
            stamp.check(&path)?;
            Ok(Done::Movie(
                Movie::new(SavedMovie { path, probe, stamp })?,
                false,
            ))
        });
    }

    fn open_audio(&mut self, ctx: &egui::Context) {
        let Some(path) = FileDialog::new()
            .set_title("Add audio from a file")
            .add_filter(
                "Audio or movies",
                &[
                    "mka", "mkv", "mp4", "mov", "webm", "mp3", "m4a", "aac", "ac3", "eac3", "dts",
                    "flac", "ogg", "opus", "wav",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        self.start(ctx, "Reading audio tracks…", None, move |_| {
            let tracks: Vec<_> = media::probe(&path)?
                .streams
                .into_iter()
                .filter(|stream| stream.codec_type == "audio")
                .map(EditableTrack::new)
                .collect();
            if tracks.is_empty() {
                return Err("That file doesn’t contain an audio track.".into());
            }
            Ok(Done::Audio(AudioFile { path, tracks }))
        });
    }

    fn open_subtitles(&mut self) {
        if let Some(paths) = FileDialog::new()
            .set_title("Add SRT subtitles")
            .add_filter("SubRip subtitles", &["srt"])
            .pick_files()
        {
            self.subs.extend(paths.into_iter().map(|path| {
                SubtitleFile {
                    title: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path,
                    edits: Edits::default(),
                    removed: false,
                    playback: Playback::default(),
                }
            }));
        }
    }

    fn export_one(&mut self, ctx: &egui::Context, job: TrackExport) {
        let marker = job
            .stream
            .map(|index| format!("track-{index}"))
            .unwrap_or_else(|| {
                if job.edits != Edits::default() {
                    "edited".into()
                } else {
                    "copy".into()
                }
            });
        let Some(output) = choose_output(
            &job.path,
            "Export track",
            job.format.description(),
            &marker,
            job.format.suffix(),
        ) else {
            return;
        };
        self.start(ctx, "Exporting track…", None, move |_| {
            media::export_track(job, &output).map(Done::Saved)
        });
    }

    fn confirm_replace(&mut self, ctx: &egui::Context) {
        let movie = self.movie.as_ref().expect("movie loaded");
        let mut replace = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("replace movie")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading("Replace the original movie?");
            ui.label(movie.info.path.file_name().unwrap_or_default().to_string_lossy());
            ui.label("Removed tracks can’t be recovered from the saved file. Use Save As to keep the original.");
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                replace = ui.button("Replace original").clicked();
            });
        });
        if replace {
            let output = movie.info.path.clone();
            self.confirm_save = false;
            self.export_movie(ctx, output, true);
        } else if cancel || modal.should_close() {
            self.confirm_save = false;
        }
    }

    fn save_as(&mut self, ctx: &egui::Context) {
        let movie = self.movie.as_ref().expect("movie loaded");
        let Some(output) = choose_output(
            &movie.info.path,
            "Save movie as",
            movie.container.label(),
            "edited",
            movie.container.extension(&movie.info.path),
        ) else {
            return;
        };
        self.export_movie(ctx, output, false);
    }

    fn export_movie(&mut self, ctx: &egui::Context, output: PathBuf, replace: bool) {
        let movie = self.movie.as_ref().expect("movie loaded");
        let mut additions = Vec::new();
        for item in &self.audio {
            let keep: Vec<_> = item
                .tracks
                .iter()
                .filter_map(EditableTrack::selection)
                .collect();
            if !keep.is_empty() {
                additions.push(Addition::Audio {
                    path: item.path.clone(),
                    keep,
                });
            }
        }
        additions.extend(self.subs.iter().filter(|item| !item.removed).map(|item| {
            Addition::Subtitle {
                path: item.path.clone(),
                edits: item.edits,
                metadata: item.metadata(),
            }
        }));
        let job = Export {
            movie: movie.info.path.clone(),
            source: movie.info.stamp,
            container: movie.container,
            keep: movie
                .tracks
                .iter()
                .filter_map(EditableTrack::selection)
                .collect(),
            additions,
            output,
            replace,
        };
        self.start(
            ctx,
            "Saving movie…",
            movie.info.probe.format.duration(),
            move |progress| {
                Ok(Done::Movie(
                    Movie::new(media::export(job, progress)?)?,
                    true,
                ))
            },
        );
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        message: &'static str,
        duration: Option<f64>,
        work: impl FnOnce(&mut dyn FnMut(f64)) -> Result<Done, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = work(&mut |position| send(&tx, &ctx, Event::Position(position)));
            send(&tx, &ctx, Event::Done(result));
        });
        self.notice = None;
        self.task = Some(Task {
            message,
            duration,
            progress: None,
            rx,
        });
    }

    fn poll(&mut self) {
        let Some(task) = &mut self.task else { return };
        let result = loop {
            match task.rx.try_recv() {
                Ok(Event::Position(pos)) => {
                    task.progress = Some(task.progress.unwrap_or_default().max(pos))
                }
                Ok(Event::Done(result)) => break result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    break Err("The background task stopped unexpectedly.".into());
                }
            }
        };
        self.task = None;
        match result {
            Ok(Done::Movie(movie, saved)) => {
                if saved {
                    self.notice = Some((false, format!("Saved to {}", movie.info.path.display())));
                }
                self.movie = Some(movie);
                self.audio.clear();
                self.subs.clear();
            }
            Ok(Done::Audio(file)) => self.audio.push(file),
            Ok(Done::Saved(path)) => {
                self.notice = Some((false, format!("Saved to {}", path.display())))
            }
            Ok(Done::Cues(target, cues, ass, edits)) => {
                self.preview = Some((target, Preview::new(cues, ass, edits)));
            }
            Err(err) => self.notice = Some((true, err)),
        }
    }
}

fn send(tx: &Sender<Event>, ctx: &egui::Context, event: Event) {
    let _ = tx.send(event);
    ctx.request_repaint();
}

fn choose_output(
    input: &Path,
    title: &str,
    filter: &str,
    marker: &str,
    extension: &str,
) -> Option<PathBuf> {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let mut dialog = FileDialog::new()
        .set_title(title)
        .add_filter(filter, &[extension])
        .set_file_name(format!("{stem}.{marker}.{extension}"));
    if let Some(parent) = input.parent() {
        dialog = dialog.set_directory(parent);
    }
    dialog
        .save_file()
        .map(|path| media::with_extension(path, extension))
}

fn panel() -> Frame {
    Frame::new().fill(PANEL).corner_radius(9).inner_margin(14)
}

fn track_row() -> Frame {
    Frame::new()
        .fill(ROW)
        .corner_radius(6)
        .inner_margin(Margin::symmetric(10, 6))
}

fn muted(value: impl Into<String>) -> RichText {
    RichText::new(value).color(MUTED)
}

fn filename(ui: &mut Ui, path: &Path, strong: bool) {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let label = RichText::new(name);
    ui.add(egui::Label::new(if strong { label.strong() } else { label }).truncate())
        .on_hover_text(path.to_string_lossy());
}

fn file_row(ui: &mut Ui, badge: &str, path: &Path) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(badge).size(10.0).strong().color(ACCENT));
        filename(ui, path, true);
    });
}

fn edit_track(ui: &mut Ui, track: &mut EditableTrack, container: Container) -> Option<RowAction> {
    let stream = &track.stream;
    let mut details = vec![format!("#{}", stream.index)];
    if !stream.codec_name.is_empty() {
        details.push(stream.codec_name.to_ascii_uppercase());
    }
    if let Some(channels) = stream.channels {
        details.push(format!("{channels} ch"));
    }
    ui.label(muted(details.join("  ·  ")));
    let export = title_row(
        ui,
        &mut track.title,
        &mut track.removed,
        container.supports_titles(),
    );
    let subtitle = stream.codec_type == "subtitle";
    playback_row(ui, &mut track.playback, container, subtitle);
    let preview =
        subtitle && subtitle_controls(ui, &mut track.edits, track.stream.track_format(), true);
    if export {
        Some(RowAction::Export)
    } else if preview {
        Some(RowAction::Preview)
    } else {
        None
    }
}

fn playback_row(ui: &mut Ui, playback: &mut Playback, container: Container, subtitle: bool) {
    const LANGUAGES: &[(&str, &str)] = &[
        ("eng", "English"),
        ("fas", "Persian"),
        ("ara", "Arabic"),
        ("aze", "Azerbaijani"),
        ("zho", "Chinese"),
        ("nld", "Dutch"),
        ("fra", "French"),
        ("deu", "German"),
        ("hin", "Hindi"),
        ("ita", "Italian"),
        ("jpn", "Japanese"),
        ("kor", "Korean"),
        ("kur", "Kurdish"),
        ("por", "Portuguese"),
        ("rus", "Russian"),
        ("spa", "Spanish"),
        ("tur", "Turkish"),
        ("ukr", "Ukrainian"),
        ("urd", "Urdu"),
    ];
    let language_label = |code: &str| {
        if code.is_empty() {
            "Not set".into()
        } else {
            let lookup = if code.eq_ignore_ascii_case("per") {
                "fas"
            } else {
                code
            };
            LANGUAGES
                .iter()
                .find(|(tag, _)| tag.eq_ignore_ascii_case(lookup))
                .map_or_else(|| code.to_owned(), |(_, name)| format!("{name} ({code})"))
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(muted("Language"));
        ui.add_enabled_ui(container.supports_language(), |ui| {
            egui::ComboBox::from_id_salt("language")
                .selected_text(language_label(&playback.language))
                .width(135.0)
                .height(300.0)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("ISO code");
                        ui.add(egui::TextEdit::singleline(&mut playback.language).desired_width(52.0).char_limit(3).hint_text("eng"));
                    });
                    ui.separator();
                    if ui.selectable_label(playback.language.is_empty(), "Not set").clicked() {
                        playback.language.clear();
                        ui.close();
                    }
                    for (code, _) in LANGUAGES {
                        if ui.selectable_label(playback.language.eq_ignore_ascii_case(code), language_label(code)).clicked() {
                            playback.language = (*code).into();
                            ui.close();
                        }
                    }
                }).response.on_hover_text("Language tag shown by players, separate from the track name");
        }).response.on_disabled_hover_text("AVI doesn't store track language tags.");
        ui.add_enabled(container.supports_default(), egui::Checkbox::new(&mut playback.default, "Default"))
            .on_hover_text("Suggest this track as the default. MP4 and MOV may select the first track if none is marked.")
            .on_disabled_hover_text("This format doesn't support editing the default flag.");
        if subtitle {
            ui.add_enabled(container.supports_forced(), egui::Checkbox::new(&mut playback.forced, "Forced"))
                .on_hover_text("Ask the player to show this track even when regular subtitles are off")
                .on_disabled_hover_text("Muxify edits the forced flag in MKV and WebM.");
        }
    });
}

fn subtitle_controls(
    ui: &mut Ui,
    edits: &mut Edits,
    format: TrackFormat,
    show_preview: bool,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        if !format.editable_text() {
            ui.label(muted("Text editing unavailable for this subtitle format."));
            return false;
        }
        ui.checkbox(&mut edits.persian, "Normalize Persian text")
            .on_hover_text(if format == TrackFormat::TimedText {
                "Normalize on save or export. Some timed-text styling may change."
            } else {
                "Convert Arabic yeh, kaf, and digits to Persian forms on save or export."
            });
        ui.label(muted("Text direction"));
        egui::ComboBox::from_id_salt("subtitle-direction")
            .selected_text(edits.direction.label())
            .width(105.0)
            .show_ui(ui, |ui| {
                for direction in Direction::ALL {
                    ui.selectable_value(&mut edits.direction, direction, direction.label());
                }
            });
        show_preview
            && ui
                .button("Preview…")
                .on_hover_text("Compare a random cue before saving")
                .clicked()
    })
    .inner
}

fn title_row(ui: &mut Ui, title: &mut String, removed: &mut bool, titles: bool) -> bool {
    ui.horizontal(|ui| {
        if ui
            .button(if *removed { "Restore" } else { "Remove" })
            .clicked()
        {
            *removed = !*removed;
        }
        let export = ui
            .button("Export…")
            .on_hover_text("Save just this track to a separate file")
            .clicked();
        if *removed {
            ui.label(muted("Won’t be saved"));
        } else {
            ui.add_enabled(
                titles,
                egui::TextEdit::singleline(title)
                    .desired_width(250.0)
                    .hint_text("Name shown in player"),
            )
            .on_hover_text("Track name shown in players that display track titles")
            .on_disabled_hover_text("MPEG-TS doesn’t support individual track titles");
        }
        export
    })
    .inner
}

fn movie_details(movie: &Movie) -> String {
    let mut details = vec![movie.container.label().into()];
    if let Some(video) = movie
        .tracks
        .iter()
        .map(|track| &track.stream)
        .find(|s| s.is_picture())
    {
        if !video.codec_name.is_empty() {
            details.push(video.codec_name.to_ascii_uppercase());
        }
        if let (Some(w), Some(h)) = (video.width, video.height) {
            details.push(format!("{w} × {h}"));
        }
    }
    if let Some(seconds) = movie.info.probe.format.duration() {
        let s = seconds.round() as u64;
        details.push(format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60));
    }
    details.push("Video kept".into());
    details.join("  ·  ")
}
