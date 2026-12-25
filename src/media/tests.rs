use super::*;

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
    Track { index, title: None }
}

fn named(index: u32, title: &str) -> Track {
    Track {
        index,
        title: Some(title.into()),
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
            named(2, "Renamed original audio"),
            select(3),
            select(5),
        ],
        additions: vec![
            Addition::Audio {
                path: dir.join("added audio.flac"),
                keep: vec![named(0, "Added audio")],
            },
            Addition::Subtitle {
                path: dir.join("new.srt"),
                persian: true,
                title: "Persian subtitles".into(),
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
                persian: true,
                title: "Persian".into(),
            }],
            output: output.clone(),
            replace: false,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(saved.probe.streams[1].player_title(), "Original audio");
    assert_eq!(saved.probe.streams[2].player_title(), "Persian");
    assert_eq!(saved.probe.streams[2].codec_name, "mov_text");
    for stream in ["v:0", "a:0"] {
        assert_eq!(
            packet_hashes(dir, "original.mp4", stream),
            packet_hashes(dir, "copy.mp4", stream)
        );
    }
    let srt = ffmpeg(
        dir,
        &["-i", "copy.mp4", "-map", "0:s:0", "-f", "srt", "pipe:1"],
    );
    assert!(String::from_utf8_lossy(&srt).contains("00:00:00,100 --> 00:00:00,800\nیک ۴۵۶"));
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
fn standalone_normalization_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.srt");
    let output = dir.path().join("out.srt");
    let original = "1\n00:00:00,000 --> 00:00:01,000\nيك 456\n";
    fs::write(&input, original).unwrap();
    assert!(normalize_file(&input, &input).is_err());
    normalize_file(&input, &output).unwrap();
    assert!(normalize_file(&input, &output).is_err());
    assert_eq!(fs::read_to_string(input).unwrap(), original);
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        "1\n00:00:00,000 --> 00:00:01,000\nیک ۴۵۶\n"
    );
}
