use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::{fs, thread, time::SystemTime};

use serde::Deserialize;
use tempfile::{Builder, NamedTempFile};

use crate::subtitle::{self, Edits};

#[derive(Deserialize)]
pub struct Probe {
    pub streams: Vec<Stream>,
    pub format: Format,
}

#[derive(Deserialize)]
pub struct Format {
    format_name: String,
    duration: Option<String>,
}

impl Format {
    pub fn duration(&self) -> Option<f64> {
        self.duration
            .as_deref()?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n > 0.0)
    }

    pub fn container(&self, path: &Path) -> Option<Container> {
        let formats = &self.format_name;
        let ext = path
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        Some(match (formats.as_str(), ext.as_str()) {
            ("matroska,webm", "webm") => Container::WebM,
            ("matroska,webm", _) | ("matroska", _) => Container::Mkv,
            ("mov,mp4,m4a,3gp,3g2,mj2", "mov" | "qt") => Container::Mov,
            ("mov,mp4,m4a,3gp,3g2,mj2", "mp4" | "m4v") => Container::Mp4,
            ("avi", _) => Container::Avi,
            ("mpegts", _) => Container::Ts,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mkv,
    WebM,
    Mp4,
    Mov,
    Avi,
    Ts,
}

impl Container {
    pub fn muxer(self) -> &'static str {
        match self {
            Self::Mkv => "matroska",
            Self::WebM => "webm",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Avi => "avi",
            Self::Ts => "mpegts",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mkv => "MKV",
            Self::WebM => "WebM",
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Avi => "AVI",
            Self::Ts => "MPEG-TS",
        }
    }

    pub fn extension(self, path: &Path) -> &str {
        let ext = path.extension().and_then(OsStr::to_str).unwrap_or_default();
        let lower = ext.to_ascii_lowercase();
        match (self, lower.as_str()) {
            (Self::Mkv, "mkv")
            | (Self::WebM, "webm")
            | (Self::Mp4, "mp4" | "m4v")
            | (Self::Mov, "mov" | "qt")
            | (Self::Avi, "avi")
            | (Self::Ts, "ts" | "m2ts" | "mts") => ext,
            _ => match self {
                Self::Mkv => "mkv",
                Self::WebM => "webm",
                Self::Mp4 => "mp4",
                Self::Mov => "mov",
                Self::Avi => "avi",
                Self::Ts => "ts",
            },
        }
    }

    fn is_quicktime(self) -> bool {
        matches!(self, Self::Mp4 | Self::Mov)
    }

    pub fn subtitle_note(self) -> &'static str {
        match self {
            Self::Mp4 | Self::Mov => "Added SRTs become timed text. Some styling may change.",
            Self::WebM => "Added SRTs become WebVTT. Some styling may change.",
            Self::Mkv => "Added SRTs are stored as SubRip.",
            Self::Avi | Self::Ts => "This format can’t store an added SRT track.",
        }
    }

    pub fn allows_srt(self) -> bool {
        !matches!(self, Self::Avi | Self::Ts)
    }

    pub fn supports_titles(self) -> bool {
        self != Self::Ts
    }

    pub fn supports_language(self) -> bool {
        self != Self::Avi
    }

    pub fn supports_default(self) -> bool {
        !matches!(self, Self::Avi | Self::Ts)
    }

    pub fn supports_forced(self) -> bool {
        matches!(self, Self::Mkv | Self::WebM)
    }
}

#[derive(Deserialize)]
pub struct Stream {
    pub index: u32,
    #[serde(default)]
    pub codec_type: String,
    #[serde(default)]
    pub codec_name: String,
    #[serde(default)]
    pub tags: HashMap<String, String>,
    #[serde(default)]
    pub disposition: HashMap<String, u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub channels: Option<u32>,
}

impl Stream {
    pub fn is_picture(&self) -> bool {
        self.codec_type == "video" && !self.flag("attached_pic")
    }

    pub fn flag(&self, name: &str) -> bool {
        self.disposition.get(name).copied().unwrap_or_default() != 0
    }

    pub fn tag(&self, name: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(key, value)| key.eq_ignore_ascii_case(name) && !value.trim().is_empty())
            .map(|(_, value)| value.as_str())
    }

    pub fn player_title(&self) -> &str {
        self.tag("title")
            .or_else(|| {
                self.tag("handler_name").filter(|title| {
                    !matches!(
                        *title,
                        "SoundHandler" | "SubtitleHandler" | "TextHandler" | "VideoHandler"
                    )
                })
            })
            .unwrap_or_default()
    }

    pub fn track_format(&self) -> TrackFormat {
        if self.codec_type == "audio" {
            return TrackFormat::Audio;
        }
        match self.codec_name.as_str() {
            "subrip" => TrackFormat::SubRip,
            "mov_text" => TrackFormat::TimedText,
            "ass" => TrackFormat::Ass,
            "webvtt" => TrackFormat::WebVtt,
            "hdmv_pgs_subtitle" => TrackFormat::Pgs,
            _ => TrackFormat::OtherSubtitle,
        }
    }

    pub fn subtitle_edit(&self, edits: Edits) -> SubtitleEdit {
        let mut flags: Vec<_> = self
            .disposition
            .iter()
            .filter(|(_, value)| **value != 0)
            .map(|(name, _)| name.as_str())
            .collect();
        flags.sort_unstable();
        SubtitleEdit {
            format: self.track_format(),
            edits,
            disposition: if flags.is_empty() {
                "0".into()
            } else {
                flags.join("+")
            },
        }
    }
}

pub fn probe(path: &Path) -> Result<Probe, String> {
    let path = local_path(path)?;
    let output = tool("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
            "-i",
        ])
        .arg(&path)
        .output()
        .map_err(|err| launch_error("ffprobe", err))?;
    let bytes = checked_output(output, "Couldn't read the media file")?;
    serde_json::from_slice(&bytes).map_err(|err| format!("Couldn't read track information: {err}"))
}

pub struct Export {
    pub movie: PathBuf,
    pub source: Stamp,
    pub container: Container,
    pub keep: Vec<Track>,
    pub additions: Vec<Addition>,
    pub output: PathBuf,
    pub replace: bool,
}

pub struct Track {
    pub index: u32,
    pub metadata: TrackMetadata,
    pub subtitle_edit: Option<SubtitleEdit>,
}

#[derive(Default)]
pub struct TrackMetadata {
    pub title: Option<String>,
    pub language: Option<String>,
    pub default: Option<bool>,
    pub forced: Option<bool>,
}

impl TrackMetadata {
    fn write_args(
        &self,
        cmd: &mut Command,
        index: usize,
        container: Container,
        base_disposition: Option<&str>,
    ) -> Result<(), String> {
        let specifier = format!("-metadata:s:{index}");
        if let Some(title) = &self.title {
            cmd.arg(&specifier).arg(format!("title={title}"));
            if container.is_quicktime() {
                cmd.arg(&specifier).arg(format!("handler_name={title}"));
            }
        }
        if let Some(code) = &self.language {
            let code = code.trim().to_ascii_lowercase();
            if !code.is_empty()
                && (code.len() != 3 || !code.bytes().all(|ch| ch.is_ascii_lowercase()))
            {
                return Err(format!(
                    "“{code}” isn't a three-letter language code. Use a code like eng or fas, or leave it blank."
                ));
            }
            let code = match (container, code.as_str()) {
                (Container::Mov, "fas") => "per", // QuickTime's legacy language table.
                (_, "und") => "",
                (_, code) => code,
            };
            cmd.arg(&specifier).arg(format!("language={code}"));
        }
        // Relative edits preserve existing commentary, accessibility, and other flags.
        let mut flags = base_disposition.unwrap_or_default().to_owned();
        for (flag, value) in [("default", self.default), ("forced", self.forced)] {
            if let Some(value) = value {
                flags.push(if value { '+' } else { '-' });
                flags.push_str(flag);
            }
        }
        if !flags.is_empty() {
            cmd.arg(format!("-disposition:{index}")).arg(flags);
        }
        Ok(())
    }
}

pub struct SubtitleEdit {
    format: TrackFormat,
    disposition: String,
    edits: Edits,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrackFormat {
    Audio,
    SubRip,
    TimedText,
    Ass,
    WebVtt,
    Pgs,
    OtherSubtitle,
}

impl TrackFormat {
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Audio => "mka",
            Self::SubRip | Self::TimedText => "srt",
            Self::Ass => "ass",
            Self::WebVtt => "vtt",
            Self::Pgs => "sup",
            Self::OtherSubtitle => "mks",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Audio => "Matroska audio",
            Self::SubRip | Self::TimedText => "SubRip subtitle",
            Self::Ass => "ASS subtitle",
            Self::WebVtt => "WebVTT subtitle",
            Self::Pgs => "PGS subtitle",
            Self::OtherSubtitle => "Matroska subtitle",
        }
    }

    fn muxer(self) -> &'static str {
        match self {
            Self::Audio | Self::OtherSubtitle => "matroska",
            Self::SubRip | Self::TimedText => "srt",
            Self::Ass => "ass",
            Self::WebVtt => "webvtt",
            Self::Pgs => "sup",
        }
    }

    pub fn editable_text(self) -> bool {
        matches!(
            self,
            Self::SubRip | Self::TimedText | Self::Ass | Self::WebVtt
        )
    }

    fn apply(self, file: &Path, edits: Edits) -> Result<(), String> {
        if !self.editable_text() {
            return Err("This subtitle format doesn't support text edits.".into());
        }
        let text = fs::read_to_string(file)
            .map_err(|err| format!("Couldn't read the subtitle text: {err}"))?;
        fs::write(file, subtitle::edit_file(&text, self == Self::Ass, edits))
            .map_err(|err| format!("Couldn't write the edited subtitle: {err}"))
    }
}

pub struct TrackExport {
    pub path: PathBuf,
    pub stream: Option<u32>, // None for an SRT sidecar.
    pub stamp: Option<Stamp>,
    pub format: TrackFormat,
    pub metadata: TrackMetadata,
    pub edits: Edits,
}

pub fn export_track(job: TrackExport, output: &Path) -> Result<PathBuf, String> {
    let path = local_path(&job.path)?;
    let output = local_path(output)?;
    ensure_new(&output)?;
    if let Some(stamp) = job.stamp {
        stamp.check(&path)?;
    }
    let mut file = staged_file(&output, &format!(".{}", job.format.suffix()))?;
    if let Some(index) = job.stream {
        extract(&path, index, job.format, Some(&job.metadata), file.path())?;
        if job.edits != Edits::default() {
            job.format.apply(file.path(), job.edits)?;
        }
    } else {
        file.write_all(subtitle::prepare(&path, job.edits)?.as_bytes())
            .map_err(|err| format!("Couldn't write the subtitle: {err}"))?;
    }
    if let Some(stamp) = job.stamp {
        stamp.check(&path)?;
    }
    publish(file, &output)?;
    Ok(output)
}

pub fn preview_cues(job: &TrackExport) -> Result<(Vec<String>, bool), String> {
    if !job.format.editable_text() {
        return Err("This track doesn't contain supported subtitle text.".into());
    }
    let path = local_path(&job.path)?;
    if let Some(stamp) = job.stamp {
        stamp.check(&path)?;
    }
    let ass = job.format == TrackFormat::Ass;
    let text = if let Some(index) = job.stream {
        let file = Builder::new()
            .suffix(&format!(".{}", job.format.suffix()))
            .tempfile()
            .map_err(|err| format!("Couldn't stage the subtitle for preview: {err}"))?;
        extract(&path, index, job.format, None, file.path())?;
        fs::read_to_string(file.path())
            .map_err(|err| format!("Couldn't read the subtitle preview: {err}"))?
    } else {
        subtitle::read_srt(&path, job.edits.persian)?
    };
    if let Some(stamp) = job.stamp {
        stamp.check(&path)?;
    }
    let cues = subtitle::cues(&text, ass);
    if cues.is_empty() {
        return Err("No text cues found to preview.".into());
    }
    Ok((cues, ass))
}

fn extract(
    path: &Path,
    index: u32,
    format: TrackFormat,
    metadata: Option<&TrackMetadata>,
    output: &Path,
) -> Result<(), String> {
    let mut cmd = tool("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-xerror",
        "-y",
        "-abort_on",
        "empty_output",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(path)
    .args([
        "-map",
        &format!("0:{index}"),
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-c",
        if format == TrackFormat::TimedText {
            "subrip"
        } else {
            "copy"
        },
    ]);
    if matches!(format, TrackFormat::Audio | TrackFormat::OtherSubtitle) {
        // Older FFmpeg defaults to inferring a default track in Matroska.
        cmd.args(["-default_mode", "passthrough"]);
        cmd.args(["-map_metadata:s:0", &format!("0:s:{index}")]);
        if let Some(metadata) = metadata {
            metadata.write_args(&mut cmd, 0, Container::Mkv, None)?;
        }
    }
    let result = cmd
        .args(["-f", format.muxer()])
        .arg(output)
        .output()
        .map_err(|err| launch_error("ffmpeg", err))?;
    checked_output(result, "Couldn't export the track")?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    size: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl Stamp {
    pub fn read(path: &Path) -> Result<Self, String> {
        let meta = fs::metadata(path)
            .map_err(|err| format!("Couldn't check {}: {err}", path.display()))?;
        if !meta.is_file() {
            return Err("Choose a regular movie file.".into());
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: meta.len(),
            modified: meta
                .modified()
                .map_err(|err| format!("Couldn't read the movie's modification time: {err}"))?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino()),
        })
    }

    pub fn check(self, path: &Path) -> Result<(), String> {
        if Self::read(path)? == self {
            Ok(())
        } else {
            Err("The original movie changed after it was opened. Reopen it before saving.".into())
        }
    }
}

pub struct SavedMovie {
    pub path: PathBuf,
    pub probe: Probe,
    pub stamp: Stamp,
}

pub enum Addition {
    Audio {
        path: PathBuf,
        keep: Vec<Track>,
    },
    Subtitle {
        path: PathBuf,
        edits: Edits,
        metadata: TrackMetadata,
    },
}

struct MappedTrack<'a> {
    input: usize,
    stream: u32,
    metadata: &'a TrackMetadata,
    // A text edit creates a new input but keeps the original metadata and flags.
    edited: Option<(u32, &'a SubtitleEdit)>,
    sidecar: bool,
}

pub fn export(job: Export, mut progress: impl FnMut(f64)) -> Result<SavedMovie, String> {
    let movie = local_path(&job.movie)?;
    let output = local_path(&job.output)?;
    job.source.check(&movie)?;
    let permissions = if job.replace {
        if movie != output {
            return Err("Save can only replace the movie that is open.".into());
        }
        Some(replacement_permissions(&movie)?)
    } else {
        ensure_new(&output)?;
        None
    };
    let temporary = staged_file(&output, &format!(".{}", job.container.extension(&movie)))?;
    let mut prepared_subs = Vec::new();
    let mut input = 1;
    let mut cmd = tool("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-nostats",
        "-xerror",
        "-progress",
        "pipe:1",
        "-y", // The only target is the new temporary file, not the chosen path.
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(&movie);

    let mut maps = Vec::new();
    for track in &job.keep {
        if let Some(edit) = &track.subtitle_edit {
            let file = Builder::new()
                .suffix(&format!(".{}", edit.format.suffix()))
                .tempfile()
                .map_err(|err| format!("Couldn't stage the subtitle: {err}"))?;
            extract(&movie, track.index, edit.format, None, file.path())?;
            edit.format.apply(file.path(), edit.edits)?;
            cmd.args([
                "-protocol_whitelist",
                "file",
                "-f",
                edit.format.muxer(),
                "-i",
            ])
            .arg(file.path());
            maps.push(MappedTrack {
                input,
                stream: 0,
                metadata: &track.metadata,
                edited: Some((track.index, edit)),
                sidecar: false,
            });
            input += 1;
            prepared_subs.push(file);
        } else {
            maps.push(MappedTrack {
                input: 0,
                stream: track.index,
                metadata: &track.metadata,
                edited: None,
                sidecar: false,
            });
        }
    }
    for addition in &job.additions {
        match addition {
            Addition::Audio { path, keep } => {
                cmd.args(["-protocol_whitelist", "file", "-i"])
                    .arg(local_path(path)?);
                for track in keep {
                    maps.push(MappedTrack {
                        input,
                        stream: track.index,
                        metadata: &track.metadata,
                        edited: None,
                        sidecar: false,
                    });
                }
            }
            Addition::Subtitle {
                path,
                edits,
                metadata,
            } => {
                if !job.container.allows_srt() {
                    return Err(job.container.subtitle_note().into());
                }
                let mut prepared = Builder::new()
                    .suffix(".srt")
                    .tempfile()
                    .map_err(|err| format!("Couldn't stage the subtitle: {err}"))?;
                let text = subtitle::prepare(path, *edits)?;
                prepared
                    .write_all(text.as_bytes())
                    .map_err(|err| format!("Couldn't stage the subtitle: {err}"))?;
                cmd.args(["-protocol_whitelist", "file", "-f", "srt", "-i"])
                    .arg(prepared.path());
                maps.push(MappedTrack {
                    input,
                    stream: 0,
                    metadata,
                    edited: None,
                    sidecar: true,
                });
                prepared_subs.push(prepared);
            }
        }
        input += 1;
    }
    if maps.is_empty() {
        return Err("There are no tracks to save.".into());
    }
    let expected_tracks = maps.len();
    let explicit_metadata = maps.iter().any(|track| track.edited.is_some());
    for (index, track) in maps.iter().enumerate() {
        cmd.arg("-map")
            .arg(format!("{}:{}", track.input, track.stream));
        if explicit_metadata {
            // An explicit stream metadata map turns off FFmpeg's implicit ones.
            let (input, stream) = track
                .edited
                .map(|(original, _)| (0, original))
                .unwrap_or((track.input, track.stream));
            cmd.arg(format!("-map_metadata:s:{index}"))
                .arg(format!("{input}:s:{stream}"));
        }
        let base = track
            .edited
            .map(|(_, edit)| edit.disposition.as_str())
            .or(track.sidecar.then_some("0"));
        track
            .metadata
            .write_args(&mut cmd, index, job.container, base)?;
    }
    cmd.args(["-map_metadata", "0", "-map_chapters", "0", "-c", "copy"]);
    let subtitle_codec = match job.container {
        Container::Mp4 | Container::Mov => Some("mov_text"),
        Container::WebM => Some("webvtt"),
        _ => None,
    };
    for (index, track) in maps.iter().enumerate() {
        let codec = if track
            .edited
            .is_some_and(|(_, edit)| edit.format == TrackFormat::TimedText)
        {
            Some("mov_text")
        } else if track.sidecar {
            subtitle_codec
        } else {
            None
        };
        if let Some(codec) = codec {
            cmd.arg(format!("-c:{index}")).arg(codec);
        }
    }
    if job.container.is_quicktime() {
        cmd.args(["-movflags", "+faststart", "-write_tmcd", "0"]);
    }
    if matches!(job.container, Container::Mkv | Container::WebM) {
        cmd.args(["-default_mode", "passthrough"]);
    }
    if job.container == Container::Ts
        && job.container.extension(&movie).eq_ignore_ascii_case("m2ts")
    {
        cmd.args(["-mpegts_m2ts_mode", "1"]);
    }
    cmd.args(["-f", job.container.muxer()])
        .arg(temporary.path());

    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| launch_error("ffmpeg", err))?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    for line in BufReader::new(child.stdout.take().expect("piped stdout"))
        .lines()
        .map_while(Result::ok)
    {
        if let Some(micros) = line.strip_prefix("out_time_us=")
            && let Ok(micros) = micros.parse::<i64>()
        {
            progress(micros.max(0) as f64 / 1_000_000.0);
        }
    }
    let status = child.wait();
    let stderr = reader.join().unwrap_or_default();
    if !status
        .map_err(|err| format!("Couldn't wait for FFmpeg: {err}"))?
        .success()
    {
        return Err(process_error(
            &format!(
                "Couldn't save as {}. Check that the selected codecs fit this format",
                job.container.label()
            ),
            &stderr,
        ));
    }
    let probe = probe(temporary.path())?;
    if probe.streams.len() < expected_tracks || !probe.streams.iter().any(Stream::is_picture) {
        return Err("The output is missing tracks. The original was not replaced.".into());
    }
    if let Some(permissions) = permissions {
        temporary
            .as_file()
            .set_permissions(permissions)
            .map_err(|err| format!("Couldn't preserve the original file permissions: {err}"))?;
    }
    temporary
        .as_file()
        .sync_all()
        .map_err(|err| format!("Couldn't sync the new movie: {err}"))?;
    let stamp = Stamp::read(temporary.path())?;
    job.source.check(&movie)?;
    if job.replace {
        replacement_permissions(&movie)?;
        temporary
            .persist(&output)
            .map_err(|err| format!("Couldn't replace {}: {}", output.display(), err.error))?;
    } else {
        publish(temporary, &output)?;
    }
    Ok(SavedMovie {
        path: output,
        probe,
        stamp,
    })
}

fn local_path(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|err| format!("Couldn't resolve {}: {err}", path.display()))
}

fn ensure_new(output: &Path) -> Result<(), String> {
    match fs::symlink_metadata(output) {
        Ok(_) => Err(format!(
            "{} already exists. Choose a new name.",
            output.display()
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Couldn't check {}: {err}", output.display())),
    }
}

fn replacement_permissions(path: &Path) -> Result<fs::Permissions, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| format!("Couldn't check {}: {err}", path.display()))?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err(
            "Save can't replace a read-only file or symbolic link. Use Save As instead.".into(),
        );
    }
    Ok(meta.permissions())
}

fn staged_file(output: &Path, suffix: &str) -> Result<NamedTempFile, String> {
    let dir = output
        .parent()
        .ok_or("Choose a file name for the output.")?;
    Builder::new()
        .prefix(".muxify-")
        .suffix(suffix)
        .tempfile_in(dir)
        .map_err(|err| format!("Couldn't create an output file in {}: {err}", dir.display()))
}

fn tool(program: &str) -> Command {
    let name = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_owned()
    };
    let next_to_app = std::env::current_exe()
        .ok()
        .map(|path| path.with_file_name(&name));
    let path = next_to_app
        .into_iter()
        .chain(
            ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"]
                .into_iter()
                .filter(|_| cfg!(target_os = "macos"))
                .map(|dir| Path::new(dir).join(&name)),
        )
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(&name));
    let cmd = Command::new(path);
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = cmd;
        cmd.creation_flags(0x08000000);
        cmd
    };
    cmd
}

fn publish(file: NamedTempFile, output: &Path) -> Result<(), String> {
    file.persist_noclobber(output)
        .map(|_| ())
        .map_err(|err| format!("Couldn't save {}: {}", output.display(), err.error))
}

fn launch_error(program: &str, error: io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        format!(
            "Couldn't find {program}. Install FFmpeg and make sure ffmpeg and ffprobe are on PATH."
        )
    } else {
        format!("Couldn't start {program}: {error}")
    }
}

fn checked_output(output: Output, context: &str) -> Result<Vec<u8>, String> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(process_error(context, &output.stderr))
    }
}

fn process_error(context: &str, stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let text = text.trim();
    if text.is_empty() {
        format!("{context}.")
    } else {
        format!("{context}:\n{text}")
    }
}

pub fn with_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    if !path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|current| current.eq_ignore_ascii_case(extension))
    {
        let mut name = path.into_os_string();
        name.push(".");
        name.push(extension);
        path = PathBuf::from(name);
    }
    path
}

#[cfg(test)]
mod tests;
