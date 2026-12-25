use std::borrow::Cow;
use std::fs;
use std::path::Path;

use encoding_rs::{Encoding, WINDOWS_1256};

/// Matroska expects UTF-8 text. Accept UTF-8 or a Unicode BOM, and only
/// assume Windows-1256 when the user opts in to Persian normalization.
pub fn prepare(path: &Path, persian: bool) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|err| format!("Couldn't read {}: {err}", path.display()))?;
    let text = if let Some((encoding, bom_len)) = Encoding::for_bom(&bytes) {
        encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[bom_len..])
            .ok_or_else(|| format!("{} contains invalid Unicode.", path.display()))?
    } else if let Ok(text) = std::str::from_utf8(&bytes) {
        Cow::Borrowed(text)
    } else if persian {
        WINDOWS_1256
            .decode_without_bom_handling_and_without_replacement(&bytes)
            .ok_or_else(|| format!("Couldn't decode {} as Windows-1256.", path.display()))?
    } else {
        return Err(format!(
            "{} isn't UTF-8 or BOM-marked UTF-16. For older Persian SRT files, try enabling Persian normalization.",
            path.display()
        ));
    };
    if !text.lines().any(is_timing_line) {
        return Err(format!("No SRT timecodes found in {}.", path.display()));
    }
    Ok(if persian {
        normalize(&text)
    } else {
        text.into_owned()
    })
}

fn timestamp(text: &str) -> bool {
    let Some((clock, fraction)) = text.split_once([',', '.']) else {
        return false;
    };
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    let parts = clock.split(':');
    (2..=3).contains(&parts.clone().count()) && parts.into_iter().all(digits) && digits(fraction)
}

fn is_timing_line(line: &str) -> bool {
    line.split_once("-->").is_some_and(|(start, end)| {
        timestamp(start.trim()) && end.split_whitespace().next().is_some_and(timestamp)
    })
}

pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n').peekable();
    let webvtt = text.starts_with("WEBVTT");
    let mut skip_block = webvtt; // WebVTT header
    let mut in_cue = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_cue = false;
            skip_block = false;
        } else if skip_block
            || (webvtt
                && !in_cue
                && matches!(
                    trimmed.split_whitespace().next(),
                    Some("NOTE" | "STYLE" | "REGION")
                ))
        {
            skip_block = true;
        } else if is_timing_line(trimmed) {
            in_cue = true;
        } else if in_cue
            && !(trimmed.bytes().all(|byte| byte.is_ascii_digit())
                && lines.peek().is_some_and(|next| is_timing_line(next)))
        {
            normalize_cue_line(line, &mut out, false);
            continue;
        }
        out.push_str(line);
    }
    out
}

/// FFmpeg emits ASS events with Text as the tenth field. Only that field
/// contains dialogue; the others include style, timing, and margins.
pub fn normalize_ass(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let dialogue = line.strip_prefix("Dialogue:");
        if let Some(text) = dialogue.and_then(|body| body.splitn(10, ',').nth(9)) {
            out.push_str(&line[..line.len() - text.len()]);
            normalize_cue_line(text, &mut out, true);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn normalize_cue_line(mut line: &str, out: &mut String, ass: bool) {
    const DIGITS: [char; 10] = ['۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹'];
    let mut drawing = false;
    while !line.is_empty() {
        // Leave inline formatting and HTML entities such as &#160; intact.
        let markup_end = if line.starts_with('<') {
            line.find('>').filter(|&end| {
                line.as_bytes()
                    .get(1)
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
                    || timestamp(&line[1..end])
            })
        } else if line.starts_with("{\\") {
            line.find('}')
        } else if line.starts_with('&') {
            line.find(';').filter(|&end| {
                end > 1
                    && line.as_bytes()[1..end]
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || *b == b'#')
            })
        } else {
            None
        };
        if let Some(end) = markup_end {
            if ass && line.starts_with("{\\") {
                for tag in line[1..end].split('\\') {
                    if let Some(value) = tag
                        .strip_prefix('p')
                        .and_then(|value| value.trim().parse::<u32>().ok())
                    {
                        drawing = value != 0;
                    }
                }
            }
            out.push_str(&line[..=end]);
            line = &line[end + 1..];
            continue;
        }
        let ch = line.chars().next().unwrap();
        out.push(if drawing {
            ch
        } else {
            match ch {
                'ي' | 'ى' => 'ی',
                'ك' => 'ک',
                '0'..='9' => DIGITS[(ch as u32 - '0' as u32) as usize],
                '٠'..='٩' => DIGITS[(ch as u32 - '٠' as u32) as usize],
                _ => ch,
            }
        });
        line = &line[ch.len_utf8()..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_cue_text_but_not_numbering_timecodes_or_formatting() {
        let before = "1\r\n00:00:01,456 --> 00:00:03,000 X1:42\r\n<font size=\"12\">يك ٤٥٦</font> &#160; 456 {\\an8} مى\r\n\r\n2\r\n00:00:03.000 --> 00:00:05.000\r\n3";
        let after = "1\r\n00:00:01,456 --> 00:00:03,000 X1:42\r\n<font size=\"12\">یک ۴۵۶</font> &#160; ۴۵۶ {\\an8} می\r\n\r\n2\r\n00:00:03.000 --> 00:00:05.000\r\n۳";
        assert_eq!(normalize(before), after);
        assert_eq!(normalize(after), after);
    }

    #[test]
    fn preserves_ass_styles_and_webvtt_timestamps() {
        let ass = "[V4+ Styles]\nStyle: Style456,Arial,18\n[Events]\nDialogue: 0,0:00:01.23,0:00:02.45,Style456,Araz456,0,0,0,,{\\p1}m 0 0 l 40 50{\\p0\\an7}يك, 456\n";
        assert_eq!(
            normalize_ass(ass),
            "[V4+ Styles]\nStyle: Style456,Arial,18\n[Events]\nDialogue: 0,0:00:01.23,0:00:02.45,Style456,Araz456,0,0,0,,{\\p1}m 0 0 l 40 50{\\p0\\an7}یک, ۴۵۶\n"
        );
        let vtt = "WEBVTT\n\ncue456\n00:01.456 --> 00:03.000 line:45%\n<00:01.456>يك 456\n";
        assert_eq!(
            normalize(vtt),
            "WEBVTT\n\ncue456\n00:01.456 --> 00:03.000 line:45%\n<00:01.456>یک ۴۵۶\n"
        );
    }

    #[test]
    fn accepts_legacy_persian_when_requested_and_checks_for_cues() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.srt");
        let template = "1\n00:00:00,000 --> 00:00:01,000\nيك 456\n";
        let (encoded, _, had_errors) = WINDOWS_1256.encode(template);
        assert!(!had_errors);
        fs::write(&path, &encoded).unwrap();
        assert!(prepare(&path, false).is_err());
        assert_eq!(
            prepare(&path, true).unwrap(),
            "1\n00:00:00,000 --> 00:00:01,000\nیک ۴۵۶\n"
        );
        fs::write(&path, "this is not a subtitle").unwrap();
        assert!(prepare(&path, true).is_err());
    }

    #[test]
    fn preserves_text_when_only_converting_from_utf16() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("utf16.srt");
        let text = "1\n00:00:00,000 --> 00:00:01,000\nيك 456\n";
        let bytes: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        fs::write(&path, bytes).unwrap();
        assert_eq!(prepare(&path, false).unwrap(), text);
    }
}
