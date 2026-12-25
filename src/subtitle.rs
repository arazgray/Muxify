use std::borrow::Cow;
use std::fs;
use std::path::Path;

use encoding_rs::{Encoding, WINDOWS_1256};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Direction {
    #[default]
    Original,
    Rtl,
    Ltr,
}

impl Direction {
    pub const ALL: [Self; 3] = [Self::Original, Self::Rtl, Self::Ltr];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Rtl => "Right-to-left",
            Self::Ltr => "Left-to-right",
        }
    }

    fn mark(self) -> Option<char> {
        match self {
            Self::Original => None,
            Self::Rtl => Some('\u{200f}'),
            Self::Ltr => Some('\u{200e}'),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Edits {
    pub persian: bool,
    pub direction: Direction,
}

/// Matroska expects UTF-8 text. Accept UTF-8 or a Unicode BOM, and only
/// assume Windows-1256 when the user opts in to Persian normalization.
pub fn read_srt(path: &Path, persian: bool) -> Result<String, String> {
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
    Ok(text.into_owned())
}

pub fn prepare(path: &Path, edits: Edits) -> Result<String, String> {
    let text = read_srt(path, edits.persian)?;
    Ok(if edits == Edits::default() {
        text
    } else {
        edit_file(&text, false, edits)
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

#[derive(PartialEq, Eq)]
enum Line {
    Timing,
    Text,
    Other,
}

fn cue_lines(text: &str, mut visit: impl FnMut(&str, Line)) {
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
            visit(line, Line::Timing);
            continue;
        } else if in_cue
            && !(trimmed.bytes().all(|byte| byte.is_ascii_digit())
                && lines.peek().is_some_and(|next| is_timing_line(next)))
        {
            visit(line, Line::Text);
            continue;
        }
        visit(line, Line::Other);
    }
}

pub fn edit_file(text: &str, ass: bool, edits: Edits) -> String {
    let mut out = String::with_capacity(text.len());
    if ass {
        for line in text.split_inclusive('\n') {
            if let Some(text) = ass_dialogue(line) {
                out.push_str(&line[..line.len() - text.len()]);
                out.push_str(&edit_cue(text, true, edits));
            } else {
                out.push_str(line);
            }
        }
    } else {
        cue_lines(text, |line, role| {
            if role == Line::Text {
                out.push_str(&edit_cue(line, false, edits));
            } else {
                out.push_str(line);
            }
        });
    }
    out
}

fn ass_dialogue(line: &str) -> Option<&str> {
    // FFmpeg emits ASS events with Text as the tenth field.
    line.strip_prefix("Dialogue:")?.splitn(10, ',').nth(9)
}

pub fn cues(text: &str, ass: bool) -> Vec<String> {
    if ass {
        return text
            .lines()
            .filter_map(ass_dialogue)
            .filter(|line| !plain_text(line, true).trim().is_empty())
            .map(str::to_owned)
            .collect();
    }
    let mut cues = Vec::new();
    let mut cue = String::new();
    let mut flush = |cue: &mut String| {
        if !plain_text(cue, false).trim().is_empty() {
            cues.push(std::mem::take(cue));
        }
        cue.clear();
    };
    cue_lines(text, |line, role| {
        if role == Line::Text {
            cue.push_str(line);
        } else {
            flush(&mut cue);
        }
    });
    flush(&mut cue);
    cues
}

pub fn edit_cue(text: &str, ass: bool, edits: Edits) -> String {
    let mut out = String::with_capacity(text.len());
    if edits.persian {
        // ASS drawing mode can span soft/hard line breaks in a dialogue event.
        normalize_cue_line(text, &mut out, ass);
    } else {
        out.push_str(text);
    }
    let Some(mark) = edits.direction.mark() else {
        return out;
    };
    let mut result = String::with_capacity(out.len());
    let mut drawing = false;
    let mut line_drawing = false;
    let mut start = 0;
    walk(&out, ass, |at, token| match token {
        Token::Break(value) => {
            force_line(&out[start..at], ass, mark, line_drawing, &mut result);
            result.push_str(value);
            start = at + value.len();
            line_drawing = drawing;
        }
        Token::Markup(tag) => update_drawing(tag, ass, &mut drawing),
        _ => (),
    });
    force_line(&out[start..], ass, mark, line_drawing, &mut result);
    result
}

fn is_direction_mark(ch: char) -> bool {
    matches!(ch, '\u{200e}' | '\u{200f}' | '\u{061c}')
}

fn closing_mark(ch: char) -> Option<char> {
    match ch {
        '\u{202a}' | '\u{202b}' | '\u{202d}' | '\u{202e}' => Some('\u{202c}'),
        '\u{2066}' | '\u{2067}' | '\u{2068}' => Some('\u{2069}'),
        _ => None,
    }
}

fn unwrap_outer(text: &str) -> Option<&str> {
    let open = text.chars().next()?;
    let close = closing_mark(open)?;
    let inside = text.strip_prefix(open)?.strip_suffix(close)?;
    let mut stack = vec![close];
    for ch in inside.chars() {
        if let Some(end) = closing_mark(ch) {
            stack.push(end);
        } else if Some(&ch) == stack.last() {
            stack.pop();
            if stack.is_empty() {
                return None; // The opening control encloses only part of the line.
            }
        }
    }
    (stack.len() == 1).then_some(inside)
}

fn force_line(line: &str, ass: bool, mark: char, initial_drawing: bool, out: &mut String) {
    let mut first = None;
    let mut last = 0;
    let mut has_content = false;
    let mut drawing = initial_drawing;
    walk(line, ass, |at, token| match token {
        Token::Markup(tag) => update_drawing(tag, ass, &mut drawing),
        Token::Char(ch) if !drawing && !ch.is_whitespace() => {
            first.get_or_insert(at);
            last = at + ch.len_utf8();
            has_content |= !is_direction_mark(ch)
                && closing_mark(ch).is_none()
                && !matches!(ch, '\u{202c}' | '\u{2069}');
        }
        Token::Entity(value) if !drawing => {
            first.get_or_insert(at);
            last = at + value.len();
            has_content = true;
        }
        _ => (),
    });
    if let Some(first) = first.filter(|_| has_content) {
        let mut body = line[first..last].trim_matches(is_direction_mark);
        while let Some(inside) = unwrap_outer(body) {
            body = inside.trim_matches(is_direction_mark);
        }
        out.push_str(&line[..first]);
        out.push(mark);
        out.push_str(body);
        out.push_str(&line[last..]);
    } else {
        out.push_str(line);
    }
}

enum Token<'a> {
    Break(&'a str),
    Markup(&'a str),
    Entity(&'a str),
    Char(char),
}

fn walk(text: &str, ass: bool, mut visit: impl FnMut(usize, Token<'_>)) {
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let (token, len) = if rest.starts_with("\r\n") {
            (Token::Break(&rest[..2]), 2)
        } else if ch == '\n' {
            (Token::Break(&rest[..1]), 1)
        } else if ass && (rest.starts_with("\\N") || rest.starts_with("\\n")) {
            (Token::Break(&rest[..2]), 2)
        } else if let Some(end) = markup_end(rest) {
            let part = &rest[..=end];
            (
                if ch == '&' {
                    Token::Entity(part)
                } else {
                    Token::Markup(part)
                },
                part.len(),
            )
        } else {
            (Token::Char(ch), ch.len_utf8())
        };
        visit(text.len() - rest.len(), token);
        rest = &rest[len..];
    }
}

fn update_drawing(tag: &str, ass: bool, drawing: &mut bool) {
    if ass && tag.starts_with("{\\") {
        for tag in tag[1..tag.len() - 1].split('\\') {
            if let Some(value) = tag
                .strip_prefix('p')
                .and_then(|value| value.trim().parse::<u32>().ok())
            {
                *drawing = value != 0;
            }
        }
    }
}

pub fn plain_text(text: &str, ass: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut drawing = false;
    walk(text, ass, |_, token| match token {
        Token::Break(_) => out.push('\n'),
        Token::Markup(tag) => update_drawing(tag, ass, &mut drawing),
        Token::Entity(value) if !drawing => {
            let decoded = match value {
                "&amp;" => Some('&'),
                "&lt;" => Some('<'),
                "&gt;" => Some('>'),
                "&quot;" => Some('"'),
                "&apos;" => Some('\''),
                "&nbsp;" => Some('\u{00a0}'),
                "&lrm;" => Some('\u{200e}'),
                "&rlm;" => Some('\u{200f}'),
                _ => value
                    .strip_prefix("&#")
                    .and_then(|digits| digits.strip_suffix(';'))
                    .and_then(|digits| {
                        if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            digits.parse().ok()
                        }
                    })
                    .and_then(char::from_u32),
            };
            if let Some(ch) = decoded {
                out.push(ch);
            } else {
                out.push_str(value);
            }
        }
        Token::Char(ch) if !drawing => out.push(ch),
        _ => (),
    });
    if ass {
        out.replace("\\h", "\u{00a0}")
    } else {
        out
    }
}

fn markup_end(line: &str) -> Option<usize> {
    if line.starts_with('<') {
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
    }
}

fn normalize_cue_line(mut line: &str, out: &mut String, ass: bool) {
    const DIGITS: [char; 10] = ['۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹'];
    let mut drawing = false;
    while !line.is_empty() {
        // Leave inline formatting and HTML entities such as &#160; intact.
        if let Some(end) = markup_end(line) {
            update_drawing(&line[..=end], ass, &mut drawing);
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

    const PERSIAN: Edits = Edits {
        persian: true,
        direction: Direction::Original,
    };

    #[test]
    fn normalizes_cue_text_but_not_numbering_timecodes_or_formatting() {
        let before = "1\r\n00:00:01,456 --> 00:00:03,000 X1:42\r\n<font size=\"12\">يك ٤٥٦</font> &#160; 456 {\\an8} مى\r\n\r\n2\r\n00:00:03.000 --> 00:00:05.000\r\n3";
        let after = "1\r\n00:00:01,456 --> 00:00:03,000 X1:42\r\n<font size=\"12\">یک ۴۵۶</font> &#160; ۴۵۶ {\\an8} می\r\n\r\n2\r\n00:00:03.000 --> 00:00:05.000\r\n۳";
        assert_eq!(edit_file(before, false, PERSIAN), after);
        assert_eq!(edit_file(after, false, PERSIAN), after);
    }

    #[test]
    fn preserves_ass_styles_and_webvtt_timestamps() {
        let ass = "[V4+ Styles]\nStyle: Style456,Arial,18\n[Events]\nDialogue: 0,0:00:01.23,0:00:02.45,Style456,Araz456,0,0,0,,{\\p1}m 0 0 l 40 50{\\p0\\an7}يك, 456\n";
        assert_eq!(
            edit_file(ass, true, PERSIAN),
            "[V4+ Styles]\nStyle: Style456,Arial,18\n[Events]\nDialogue: 0,0:00:01.23,0:00:02.45,Style456,Araz456,0,0,0,,{\\p1}m 0 0 l 40 50{\\p0\\an7}یک, ۴۵۶\n"
        );
        let vtt = "WEBVTT\n\ncue456\n00:01.456 --> 00:03.000 line:45%\n<00:01.456>يك 456\n";
        assert_eq!(
            edit_file(vtt, false, PERSIAN),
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
        assert!(prepare(&path, Edits::default()).is_err());
        assert_eq!(
            prepare(&path, PERSIAN).unwrap(),
            "1\n00:00:00,000 --> 00:00:01,000\nیک ۴۵۶\n"
        );
        fs::write(&path, "this is not a subtitle").unwrap();
        assert!(prepare(&path, PERSIAN).is_err());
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
        assert_eq!(prepare(&path, Edits::default()).unwrap(), text);
    }

    #[test]
    fn applies_direction_to_text_only_and_replaces_outer_bidi_controls() {
        let input = "WEBVTT\n\nNOTE Leave 456 here\n00:05.000 --> 00:06.000\nComment\n\ncue456\n00:01.456 --> 00:03.000 line:45%\n<i>\u{200e}\u{202a}سلام 456!\u{202c}</i>\r\n";
        let expected = "WEBVTT\n\nNOTE Leave 456 here\n00:05.000 --> 00:06.000\nComment\n\ncue456\n00:01.456 --> 00:03.000 line:45%\n<i>\u{200f}سلام 456!</i>\r\n";
        let rtl = Edits {
            direction: Direction::Rtl,
            ..Edits::default()
        };
        assert_eq!(edit_file(input, false, rtl), expected);
        assert_eq!(edit_file(expected, false, rtl), expected);
        assert_eq!(
            cues(input, false),
            vec!["<i>\u{200e}\u{202a}سلام 456!\u{202c}</i>\r\n"]
        );
        let drawing = "{\\p1}m 0 0\\Nl 40 50{\\p0}سلام\\N123!";
        let ltr = Edits {
            direction: Direction::Ltr,
            ..Edits::default()
        };
        assert_eq!(
            edit_cue(drawing, true, ltr),
            "{\\p1}m 0 0\\Nl 40 50{\\p0}\u{200e}سلام\\N\u{200e}123!"
        );
    }
}
