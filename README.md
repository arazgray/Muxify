# Muxify

<img src="assets/muxify.png" width="80" height="80" alt="Muxify icon">

Muxify is a Rust desktop app for editing audio and subtitle tracks in your movies. It keeps the original container and copies the video and audio without re-encoding. Files are processed locally.

## Install

Download a build from [Releases](https://github.com/arazgray/Muxify/releases). Muxify needs [FFmpeg and FFprobe](https://ffmpeg.org/download.html), which aren't bundled.

- **Debian or Ubuntu (x86-64):** Install the `.deb` with `sudo apt install ./muxify_<version>_amd64.deb`.
- **Fedora (x86-64):** Install `ffmpeg-free` or another FFmpeg package that provides `ffmpeg` and `ffprobe`, then install the `.rpm` with `sudo dnf install ./muxify-<version>-1.x86_64.rpm`.
- **Other Linux distributions (x86-64):** Extract the `.tar.gz` and run `muxify`. Install FFmpeg through your package manager and ensure `ffmpeg` and `ffprobe` are on `PATH`. Linux file dialogs use your desktop's XDG portal, with Zenity as a fallback.
- **macOS (Apple silicon and Intel):** Unzip the download and drag `Muxify.app` into Applications. Install FFmpeg with `brew install ffmpeg`, or put `ffmpeg` and `ffprobe` on `PATH`. The app isn't notarized, so macOS may require you to approve it in System Settings → Privacy & Security.
- **Windows (x86-64):** Unzip the download and run `Muxify.exe`. Put `ffmpeg.exe` and `ffprobe.exe` beside it, or install FFmpeg and add it to `PATH`. The executable is unsigned.

## Edit a movie

1. Open a movie and choose **Remove** beside any track you don't want. Use **Restore** to undo that removal before saving.
2. Choose **Add audio** or **Add SRT** to attach tracks already synced to the video. Edit the name beside a track to change what players show, if the container and player support track titles.
3. **Save** asks for confirmation before replacing the original. Muxify writes and checks a temporary file before replacing it. **Save As** creates a new file in the same format and won't overwrite an existing file.

Supported containers: MKV, MP4/M4V, MOV, WebM, AVI and MPEG-TS. A track must be compatible with the movie's container. MKV copies SRT tracks as SubRip; MP4/MOV convert newly added SRTs to timed text, and WebM converts them to WebVTT. That conversion may change subtitle styling but never re-encodes video or audio. AVI and MPEG-TS can't accept added SRT tracks in Muxify. MPEG-TS doesn't support individual track titles.

**Normalize Persian text** changes `ي`/`ى` to `ی`, `ك` to `ک`, and `٤٥٦` or `456` to `۴۵۶`. Cue numbers and timings stay unchanged. You can apply it to an added SRT or use **Normalize SRT…** without opening a movie. SRT input can be UTF-8 or BOM-marked UTF-16; normalization also accepts Windows-1256.

## Build from source

Install [Rust](https://rustup.rs/) 1.88 or newer and run `cargo run --locked --release`. Run `cargo test --locked` with FFmpeg and FFprobe installed to test subtitle handling, same-format saves and packet preservation.
