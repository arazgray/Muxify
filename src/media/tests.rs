use super::*;
use crate::subtitle::Direction;

const PERSIAN: Edits = Edits {
    persian: true,
    direction: Direction::Original,
};
const RTL_PERSIAN: Edits = Edits {
    persian: true,
    direction: Direction::Rtl,
};

fn ffmpeg(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(args)
        .output()
        .expect("the integration tests require FFmpeg on PATH");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn packet_hashes(dir: &Path, file: &str, stream: &str) -> Vec<u8> {
    let output = Command::new("ffprobe")
        .current_dir(dir)
        .args([
            "-v",
            "error",
            "-select_streams",
            stream,
            "-show_packets",
            "-show_data_hash",
            "sha256",
            "-show_entries",
            "packet=data_hash",
            "-of",
            "csv=p=0",
            file,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.stdout.is_empty());
    output.stdout
}

fn select(index: u32) -> Track {
    Track {
        index,
        metadata: TrackMetadata::default(),
        subtitle_edit: None,
    }
}

fn named(index: u32, title: &str) -> Track {
    Track {
        index,
        metadata: TrackMetadata {
            title: Some(title.into()),
            ..TrackMetadata::default()
        },
        subtitle_edit: None,
    }
}

#[test]
fn removes_and_attaches_tracks_without_changing_video_or_audio_packets() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let srt = "1\n00:00:00,100 --> 00:00:00,800\n";
    fs::write(dir.join("old.srt"), format!("{srt}Keep me\n")).unwrap();
    fs::write(dir.join("drop.srt"), format!("{srt}Remove me\n")).unwrap();
    fs::write(dir.join("new.srt"), format!("{srt}يك ٤٥٦\n")).unwrap();
    fs::write(dir.join("note.txt"), "attachment").unwrap();
    fs::write(
        dir.join("chapters.txt"),
        ";FFMETADATA1\ntitle=Test Movie\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Intro\n",
    )
    .unwrap();

    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:rate=8:duration=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=8000:cl=mono:d=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=16000:cl=mono:d=1",
            "-i",
            "old.srt",
            "-i",
            "drop.srt",
            "-f",
            "ffmetadata",
            "-i",
            "chapters.txt",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-map",
            "3:s",
            "-map",
            "4:s",
            "-map_metadata",
            "5",
            "-map_chapters",
            "5",
            "-metadata:s:a:0",
            "title=Removed audio",
            "-metadata:s:a:1",
            "title=Kept audio",
            "-disposition:a:1",
            "comment",
            "-attach",
            "note.txt",
            "-metadata:s:t:0",
            "mimetype=text/plain",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            "-c:s",
            "copy",
            "source movie.mkv",
        ],
    );
    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=24000:cl=stereo:d=1",
            "-c:a",
            "flac",
            "added audio.flac",
        ],
    );

    let movie = dir.join("source movie.mkv");
    let output = dir.join("new movie.mkv");
    let source = probe(&movie).unwrap();
    assert_eq!(source.streams.len(), 6);
    let job = Export {
        source: Stamp::read(&movie).unwrap(),
        movie,
        container: Container::Mkv,
        keep: vec![
            select(0),
            Track {
                metadata: TrackMetadata {
                    title: Some("Renamed original audio".into()),
                    language: Some("eng".into()),
                    default: Some(true),
                    ..TrackMetadata::default()
                },
                ..select(2)
            },
            Track {
                metadata: TrackMetadata {
                    language: Some("eng".into()),
                    default: Some(false),
                    ..TrackMetadata::default()
                },
                ..select(3)
            },
            select(5),
        ],
        additions: vec![
            Addition::Audio {
                path: dir.join("added audio.flac"),
                keep: vec![named(0, "Added audio")],
            },
            Addition::Subtitle {
                path: dir.join("new.srt"),
                edits: PERSIAN,
                metadata: TrackMetadata {
                    title: Some("Persian subtitles".into()),
                    language: Some("fas".into()),
                    default: Some(true),
                    forced: Some(true),
                },
            },
        ],
        output: output.clone(),
        replace: false,
    };
    assert_eq!(export(job, |_| {}).unwrap().path, output);
    let result = probe(&output).unwrap();
    let codecs: Vec<_> = result
        .streams
        .iter()
        .filter(|s| s.codec_type != "attachment")
        .map(|s| s.codec_name.as_str())
        .collect();
    assert_eq!(codecs, ["ffv1", "pcm_s16le", "subrip", "flac", "subrip"]);
    assert!(
        result
            .streams
            .iter()
            .any(|s| { s.codec_type == "attachment" && s.tag("filename") == Some("note.txt") })
    );
    assert!(
        result
            .streams
            .iter()
            .any(|s| s.codec_type == "subtitle" && s.tag("title") == Some("Persian subtitles"))
    );
    assert_eq!(
        result.streams[1].tag("title"),
        Some("Renamed original audio")
    );
    assert_eq!(result.streams[1].tag("language"), Some("eng"));
    assert!(result.streams[1].flag("default"));
    assert!(result.streams[1].flag("comment"));
    let subtitles: Vec<_> = result
        .streams
        .iter()
        .filter(|stream| stream.codec_type == "subtitle")
        .collect();
    assert_eq!(subtitles[0].tag("language"), Some("eng"));
    assert!(!subtitles[0].flag("default"));
    assert_eq!(subtitles[1].tag("language"), Some("fas"));
    assert!(subtitles[1].flag("default"));
    assert!(subtitles[1].flag("forced"));
    assert!(
        result
            .streams
            .iter()
            .any(|s| s.codec_type == "audio" && s.player_title() == "Added audio")
    );
    for (source_file, source_stream, output_stream) in [
        ("source movie.mkv", "v:0", "v:0"),
        ("source movie.mkv", "a:1", "a:0"),
        ("source movie.mkv", "s:0", "s:0"),
        ("added audio.flac", "a:0", "a:1"),
    ] {
        assert_eq!(
            packet_hashes(dir, source_file, source_stream),
            packet_hashes(dir, "new movie.mkv", output_stream)
        );
    }
    let new_srt = ffmpeg(
        dir,
        &[
            "-i",
            "new movie.mkv",
            "-map",
            "0:s:1",
            "-c",
            "copy",
            "-f",
            "srt",
            "pipe:1",
        ],
    );
    let new_srt = String::from_utf8(new_srt).unwrap();
    assert!(new_srt.contains("یک ۴۵۶"));
    assert!(new_srt.contains("00:00:00,100 --> 00:00:00,800"));
    let metadata = ffmpeg(dir, &["-i", "new movie.mkv", "-f", "ffmetadata", "pipe:1"]);
    assert!(String::from_utf8_lossy(&metadata).contains("title=Intro"));
    assert!(String::from_utf8_lossy(&metadata).contains("title=Test Movie"));
    assert_eq!(
        fs::read_to_string(dir.join("new.srt")).unwrap(),
        format!("{srt}يك ٤٥٦\n")
    );
    let extracted = dir.join("audio.mka");
    export_track(
        TrackExport {
            path: output,
            stream: Some(1),
            stamp: None,
            format: TrackFormat::Audio,
            metadata: TrackMetadata {
                title: Some("Exported audio".into()),
                language: Some("deu".into()),
                default: Some(false),
                ..TrackMetadata::default()
            },
            edits: Edits::default(),
        },
        &extracted,
    )
    .unwrap();
    let tracks = probe(&extracted).unwrap().streams;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].player_title(), "Exported audio");
    assert_eq!(tracks[0].tag("language"), Some("deu"));
    assert!(!tracks[0].flag("default"));
    assert_eq!(
        packet_hashes(dir, "new movie.mkv", "a:0"),
        packet_hashes(dir, "audio.mka", "a:0")
    );

    let failed = dir.join("failed.mkv");
    let movie = dir.join("source movie.mkv");
    let broken_job = Export {
        source: Stamp::read(&movie).unwrap(),
        movie,
        container: Container::Mkv,
        keep: vec![select(99)],
        additions: vec![],
        output: failed.clone(),
        replace: false,
    };
    assert!(export(broken_job, |_| {}).is_err());
    assert!(!failed.exists());
    assert!(fs::read_dir(dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".muxify-")
    }));
}

#[test]
fn saves_mp4_with_player_names_and_timed_text_without_encoding_av() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:rate=8:duration=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=mono:d=1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "original.mp4",
        ],
    );
    let movie = dir.join("original.mp4");
    let output = dir.join("copy.mp4");
    let sub = dir.join("persian.srt");
    fs::write(&sub, "1\n00:00:00,100 --> 00:00:00,800\nيك 456\n").unwrap();
    let stamp = Stamp::read(&movie).unwrap();
    assert!(probe(&movie).unwrap().format.container(&movie) == Some(Container::Mp4));
    let saved = export(
        Export {
            movie: movie.clone(),
            source: stamp,
            container: Container::Mp4,
            keep: vec![select(0), named(1, "Original audio")],
            additions: vec![Addition::Subtitle {
                path: sub,
                edits: Edits::default(),
                metadata: TrackMetadata {
                    title: Some("Persian".into()),
                    language: Some("fas".into()),
                    ..TrackMetadata::default()
                },
            }],
            output: output.clone(),
            replace: false,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(saved.probe.streams[1].player_title(), "Original audio");
    assert_eq!(saved.probe.streams[2].player_title(), "Persian");
    assert_eq!(saved.probe.streams[2].tag("language"), Some("fas"));
    assert_eq!(saved.probe.streams[2].codec_name, "mov_text");
    for stream in ["v:0", "a:0"] {
        assert_eq!(
            packet_hashes(dir, "original.mp4", stream),
            packet_hashes(dir, "copy.mp4", stream)
        );
    }
    let extracted = dir.join("track.srt");
    export_track(
        TrackExport {
            path: output.clone(),
            stream: Some(2),
            stamp: Some(saved.stamp),
            format: TrackFormat::TimedText,
            metadata: TrackMetadata::default(),
            edits: RTL_PERSIAN,
        },
        &extracted,
    )
    .unwrap();
    assert!(
        fs::read_to_string(extracted)
            .unwrap()
            .contains("00:00:00,100 --> 00:00:00,800\n\u{200f}یک ۴۵۶")
    );
    let normalized = export(
        Export {
            movie: output,
            source: saved.stamp,
            container: Container::Mp4,
            keep: vec![
                select(0),
                select(1),
                Track {
                    index: 2,
                    metadata: TrackMetadata::default(),
                    subtitle_edit: Some(saved.probe.streams[2].subtitle_edit(RTL_PERSIAN)),
                },
            ],
            additions: vec![],
            output: dir.join("normalized.mp4"),
            replace: false,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(normalized.probe.streams[1].player_title(), "Original audio");
    assert_eq!(normalized.probe.streams[2].player_title(), "Persian");
    assert_eq!(normalized.probe.streams[2].codec_name, "mov_text");
    let srt = ffmpeg(
        dir,
        &[
            "-i",
            "normalized.mp4",
            "-map",
            "0:s:0",
            "-f",
            "srt",
            "pipe:1",
        ],
    );
    assert!(
        String::from_utf8_lossy(&srt).contains("00:00:00,100 --> 00:00:00,800\n\u{200f}یک ۴۵۶")
    );
    for stream in ["v:0", "a:0"] {
        assert_eq!(
            packet_hashes(dir, "original.mp4", stream),
            packet_hashes(dir, "normalized.mp4", stream)
        );
    }
    stamp.check(&movie).unwrap();

    let original = fs::read(&movie).unwrap();
    let overwrite = |keep| Export {
        movie: movie.clone(),
        source: stamp,
        container: Container::Mp4,
        keep,
        additions: vec![],
        output: movie.clone(),
        replace: true,
    };
    assert!(export(overwrite(vec![select(99)]), |_| {}).is_err());
    assert_eq!(fs::read(&movie).unwrap(), original);
    assert!(export(overwrite(vec![select(1)]), |_| {}).is_err());
    assert_eq!(fs::read(&movie).unwrap(), original);
    export(overwrite(vec![select(0)]), |_| {}).unwrap();
    assert_eq!(probe(&movie).unwrap().streams.len(), 1);
    assert!(export(overwrite(vec![select(0)]), |_| {}).is_err());
}

#[test]
fn sidecar_export_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.srt");
    let output = dir.path().join("out.srt");
    let original = "1\n00:00:00,000 --> 00:00:01,000\nيك 456\n";
    fs::write(&input, original).unwrap();
    let extract = || TrackExport {
        path: input.clone(),
        stream: None,
        stamp: None,
        format: TrackFormat::SubRip,
        metadata: TrackMetadata::default(),
        edits: RTL_PERSIAN,
    };
    let (cues, ass) = preview_cues(&extract()).unwrap();
    assert!(!ass);
    assert_eq!(cues, vec!["يك 456\n"]);
    assert!(export_track(extract(), &input).is_err());
    export_track(extract(), &output).unwrap();
    assert!(export_track(extract(), &output).is_err());
    assert_eq!(fs::read_to_string(input).unwrap(), original);
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        "1\n00:00:00,000 --> 00:00:01,000\n\u{200f}یک ۴۵۶\n"
    );
}

#[test]
fn normalizes_embedded_ass_and_subrip_in_place_in_the_track_order() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("styled.ass"), concat!(
        "[Script Info]\nScriptType: v4.00+\n[V4+ Styles]\n",
        "Format: Name,Fontname,Fontsize,PrimaryColour,SecondaryColour,OutlineColour,BackColour,Bold,Italic,Underline,StrikeOut,ScaleX,ScaleY,Spacing,Angle,BorderStyle,Outline,Shadow,Alignment,MarginL,MarginR,MarginV,Encoding\n",
        "Style: Style456,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,1,2,10,10,10,1\n",
        "[Events]\nFormat: Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text\n",
        "Dialogue: 0,0:00:00.10,0:00:00.80,Style456,,0,0,0,,{\\an7}يك 456\n",
    )).unwrap();
    fs::write(
        dir.join("plain.srt"),
        "1\n00:00:00,100 --> 00:00:00,800\nيك ٤٥٦\n",
    )
    .unwrap();
    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:rate=8:d=1",
            "-i",
            "styled.ass",
            "-i",
            "plain.srt",
            "-map",
            "0:v",
            "-map",
            "1:s",
            "-map",
            "2:s",
            "-c:v",
            "ffv1",
            "-c:s",
            "copy",
            "-metadata:s:s:0",
            "language=fas",
            "-disposition:s:0",
            "forced+default",
            "text.mkv",
        ],
    );
    let movie = dir.join("text.mkv");
    let source = probe(&movie).unwrap();
    let keep = source
        .streams
        .iter()
        .map(|stream| Track {
            index: stream.index,
            metadata: TrackMetadata {
                forced: (stream.codec_name == "ass").then_some(false),
                ..TrackMetadata::default()
            },
            subtitle_edit: (stream.codec_type == "subtitle").then(|| stream.subtitle_edit(PERSIAN)),
        })
        .collect();
    let saved = export(
        Export {
            source: Stamp::read(&movie).unwrap(),
            movie,
            container: Container::Mkv,
            keep,
            additions: vec![],
            output: dir.join("edited.mkv"),
            replace: false,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(saved.probe.streams[1].tag("language"), Some("fas"));
    assert!(!saved.probe.streams[1].flag("forced"));
    assert!(saved.probe.streams[1].flag("default"));
    assert_eq!(saved.probe.streams[2].codec_name, "subrip");
    let ass = ffmpeg(
        dir,
        &[
            "-i",
            "edited.mkv",
            "-map",
            "0:s:0",
            "-c",
            "copy",
            "-f",
            "ass",
            "pipe:1",
        ],
    );
    assert!(
        String::from_utf8_lossy(&ass)
            .contains("0:00:00.10,0:00:00.80,Style456,,0,0,0,,{\\an7}یک ۴۵۶")
    );
    let srt = ffmpeg(
        dir,
        &[
            "-i",
            "edited.mkv",
            "-map",
            "0:s:1",
            "-c",
            "copy",
            "-f",
            "srt",
            "pipe:1",
        ],
    );
    assert!(String::from_utf8_lossy(&srt).contains("00:00:00,100 --> 00:00:00,800\nیک ۴۵۶"));
}

#[test]
fn normalizes_embedded_webvtt_without_converting_the_video() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("cue.vtt"),
        "WEBVTT\n\n00:00.100 --> 00:00.800\nيك 456\n",
    )
    .unwrap();
    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:rate=8:d=1",
            "-i",
            "cue.vtt",
            "-c:v",
            "libvpx-vp9",
            "-c:s",
            "copy",
            "original.webm",
        ],
    );
    let movie = dir.join("original.webm");
    let probe = probe(&movie).unwrap();
    let saved = export(
        Export {
            source: Stamp::read(&movie).unwrap(),
            movie,
            container: Container::WebM,
            keep: vec![
                select(0),
                Track {
                    index: 1,
                    metadata: TrackMetadata::default(),
                    subtitle_edit: Some(probe.streams[1].subtitle_edit(PERSIAN)),
                },
            ],
            additions: vec![],
            output: dir.join("normalized.webm"),
            replace: false,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(saved.probe.streams[1].codec_name, "webvtt");
    assert_eq!(
        packet_hashes(dir, "original.webm", "v:0"),
        packet_hashes(dir, "normalized.webm", "v:0")
    );
    let vtt = ffmpeg(
        dir,
        &[
            "-i",
            "normalized.webm",
            "-map",
            "0:s:0",
            "-c",
            "copy",
            "-f",
            "webvtt",
            "pipe:1",
        ],
    );
    assert!(String::from_utf8_lossy(&vtt).contains("00:00.100 --> 00:00.800\nیک ۴۵۶"));
}
