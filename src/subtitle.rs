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

fn is_timing_line(line: &str) -> bool {
    fn timestamp(text: &str) -> bool {
        fn digits(value: &str) -> bool {
            !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
        }
        let Some((hours, rest)) = text.split_once(':') else {
            return false;
        };
        let Some((minutes, rest)) = rest.split_once(':') else {
            return false;
        };
        let Some((seconds, millis)) = rest.split_once([',', '.']) else {
            return false;
        };
        digits(hours) && digits(minutes) && digits(seconds) && digits(millis)
    }
    line.split_once("-->").is_some_and(|(start, end)| {
        timestamp(start.trim()) && end.split_whitespace().next().is_some_and(timestamp)
    })
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n').peekable();
    let mut in_cue = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_cue = false;
        } else if is_timing_line(trimmed) {
            in_cue = true;
        } else if in_cue
            && !(trimmed.bytes().all(|byte| byte.is_ascii_digit())
                && lines.peek().is_some_and(|next| is_timing_line(next)))
        {
            normalize_cue_line(line, &mut out);
            continue;
        }
        out.push_str(line);
    }
    out
}

fn normalize_cue_line(mut line: &str, out: &mut String) {
    const DIGITS: [char; 10] = ['۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹'];
    while !line.is_empty() {
        // Leave inline formatting and HTML entities such as &#160; intact.
        let markup_end = if line.starts_with('<')
            && line
                .as_bytes()
                .get(1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
        {
            line.find('>')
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
            out.push_str(&line[..=end]);
            line = &line[end + 1..];
            continue;
        }
        let ch = line.chars().next().unwrap();
        out.push(match ch {
            'ي' | 'ى' => 'ی',
            'ك' => 'ک',
            '0'..='9' => DIGITS[(ch as u32 - '0' as u32) as usize],
            '٠'..='٩' => DIGITS[(ch as u32 - '٠' as u32) as usize],
            _ => ch,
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
