<p align="center"><img src="assets/muxify.png" width="80" height="80" alt="Muxify logo"></p>
<h1 align="center">Muxify</h1>
<p align="center">Edit audio and subtitle tracks without re-encoding your video or audio.<br>
A Rust desktop app for Linux, macOS, and Windows.</p>

By [Araz Gray](https://arazgray.com). Licensed under the [MIT License](LICENSE).

![Muxify's main editor showing audio and subtitle tracks, language tags, and playback flags](screenshot.png)

## Download

**Muxify 1.1.0** · [Latest release](https://github.com/arazgray/Muxify/releases/latest)

| Platform | Download |
| --- | --- |
| Linux — Debian, Ubuntu, Kubuntu | [x86-64 (.deb)](https://github.com/arazgray/Muxify/releases/download/v1.1.0/muxify_1.1.0_amd64.deb) |
| Linux — Fedora | [x86-64 (.rpm)](https://github.com/arazgray/Muxify/releases/download/v1.1.0/muxify-1.1.0-1.x86_64.rpm) |
| Linux — Arch and other distributions | [x86-64 (.tar.gz)](https://github.com/arazgray/Muxify/releases/download/v1.1.0/Muxify-1.1.0-linux-x86_64.tar.gz) |
| macOS | [Apple silicon and Intel (.zip)](https://github.com/arazgray/Muxify/releases/download/v1.1.0/Muxify-1.1.0-macos-universal.zip) |
| Windows | [x86-64 (.zip)](https://github.com/arazgray/Muxify/releases/download/v1.1.0/Muxify-1.1.0-windows-x86_64.zip) |

## Key features

- Add audio or SRT tracks. Rename, remove, restore, or export individual tracks.
- Set track languages and choose which tracks are marked **Default** or **Forced**, where supported by the container.
- Keep the movie's container and copy encoded video and audio instead of re-encoding them. Use **Save** to replace the original after confirmation, or **Save As** to keep it.
- Normalize Persian letters and digits in added SRTs and supported embedded text subtitles.
- Choose original, right-to-left, or left-to-right subtitle direction. **Preview…** compares a random cue before and after the change. The direction edit applies when you save the movie or export that subtitle.

## Install

Muxify processes files locally. It needs [FFmpeg and FFprobe](https://ffmpeg.org/download.html), which aren't bundled.

- **Debian or Ubuntu (x86-64):** Install the `.deb` with `sudo apt install ./muxify_<version>_amd64.deb`.
- **Fedora (x86-64):** Install `ffmpeg-free` or another FFmpeg package that provides `ffmpeg` and `ffprobe`, then install the `.rpm` with `sudo dnf install ./muxify-<version>-1.x86_64.rpm`.
- **Other Linux distributions (x86-64):** Extract the `.tar.gz` and run `muxify`. Install FFmpeg through your package manager and ensure `ffmpeg` and `ffprobe` are on `PATH`. Linux file dialogs use your desktop's XDG portal, with Zenity as a fallback.
- **macOS (Apple silicon and Intel):** Unzip the download and drag `Muxify.app` into Applications. Install FFmpeg with `brew install ffmpeg`, or put `ffmpeg` and `ffprobe` on `PATH`. The app isn't notarized, so macOS may require you to approve it in System Settings → Privacy & Security.
- **Windows (x86-64):** Unzip the download and run `Muxify.exe`. Put `ffmpeg.exe` and `ffprobe.exe` beside it, or install FFmpeg and add it to `PATH`. The executable is unsigned.

If KDE Discover shows “Unknown” for a downloaded `.deb`, look in the package description. The APT backend doesn't report the license for local packages even when the package includes it. Muxify also lists the author, website, and license under **About**.

## Edit a movie

1. Open a movie and choose **Remove** beside any track you don't want. Use **Restore** to undo that removal before saving.
2. Choose **Add audio** or **Add SRT** to attach tracks already synced to the video. Edit its name to change what players show. Use **Export** beside an audio or subtitle track to save it on its own, even if you've marked it for removal.
3. **Save** asks for confirmation before replacing the original. Muxify writes and checks a temporary file before replacing it. **Save As** creates a new file in the same format and won't overwrite an existing file.

Supported containers: MKV, MP4/M4V, MOV, WebM, AVI and MPEG-TS. A track must be compatible with the movie's container. MKV copies SRT tracks as SubRip; MP4/MOV convert newly added SRTs to timed text, and WebM converts them to WebVTT. That conversion may change subtitle styling but never re-encodes video or audio. AVI and MPEG-TS can't accept added SRT tracks in Muxify. MPEG-TS doesn't support individual track titles.

Track **Language** is separate from the name. Choose a language or enter a three-letter ISO code. **Default** is a playback hint; MP4 and MOV may still select the first track if none is marked. **Forced** is editable for MKV and WebM subtitles. Player preferences can override these flags.

**Normalize Persian text** changes `ي`/`ى` to `ی`, `ك` to `ک`, and `٤٥٦` or `456` to `۴۵۶`. Use it on an added SRT or an embedded SubRip, ASS, WebVTT, or MP4/MOV timed-text track. It applies when saving the movie or exporting that track. Bitmap subtitles such as PGS don't contain editable text. Some MP4/MOV subtitle styling can change during normalization. Added SRT files can be UTF-8 or BOM-marked UTF-16; normalization also accepts Windows-1256.

Audio exports use Matroska Audio (`.mka`) without re-encoding. Subtitle exports use SubRip (`.srt`), ASS (`.ass`), WebVTT (`.vtt`), PGS (`.sup`), or Matroska subtitles (`.mks`), depending on the track.

The direction preview uses plain text, not the player's subtitle styling or placement. Direction changes use Unicode direction marks rather than reversing the text. They don't change cue timings.

## Build from source

Install [Rust](https://rustup.rs/) 1.88 or newer and run `cargo run --locked --release`. Run `cargo test --locked` with FFmpeg and FFprobe installed to test subtitle handling, same-format saves and packet preservation.

The preview uses [Vazirmatn](https://github.com/rastikerdar/vazirmatn/tree/v33.003), bundled under the [SIL Open Font License](assets/fonts/Vazirmatn-OFL.txt).
