use crate::error::ApiError;

/// Invisible or direction changing characters let a name look like another one, or like none.
/// Besides the zero width and direction marks this covers the fillers that render as blank
/// space while counting as letters (Hangul fillers, the braille blank) and the soft hyphen.
pub fn is_hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// The first hidden character in `text` other than those `allowed`, named so a person can find
/// it: "a tab", "U+202E". None when the text is clean.
pub fn first_hidden(text: &str, allowed: &[char]) -> Option<String> {
    let c = screened(text).find(|c| is_hidden_char(*c) && !allowed.contains(c))?;
    Some(match c {
        '\t' => "a tab".into(),
        '\r' => "a carriage return".into(),
        '\n' => "a line break".into(),
        c => format!("the invisible character U+{:04X}", c as u32),
    })
}

/// "remove the tab from the bio": the message for a field with a hidden character.
pub fn hidden_error(field: &str, found: &str) -> ApiError {
    ApiError::BadRequest(format!("remove {found} from {field}"))
}

/// Windows line ends become plain ones, so text pasted from any editor is stored the same way.
pub fn normalize_lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// A character that takes part in an emoji sequence: pictographs, symbols, skin tones and the
/// emoji presentation selector.
fn is_emoji_part(c: char) -> bool {
    matches!(
        c as u32,
        0x1F000..=0x1FAFF | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F
    )
}

/// The characters of `text` for a hidden character check. A zero width joiner between two parts
/// of an emoji (the family, the rainbow flag) is how those emoji are written, so it is left out
/// of the check; anywhere else it is still caught.
pub fn screened(text: &str) -> std::vec::IntoIter<char> {
    let chars: Vec<char> = text.chars().collect();
    let kept: Vec<char> = chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| {
            !(c == '\u{200D}'
                && i > 0
                && chars.get(i + 1).copied().is_some_and(is_emoji_part)
                && is_emoji_part(chars[i - 1]))
        })
        .map(|(_, &c)| c)
        .collect();
    kept.into_iter()
}

/// Escapes text for use inside HTML element content or a double quoted attribute.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Trims a display name and rejects empty, overlong or hidden-character input.
pub fn clean_name(raw: &str, max: usize) -> Result<String, ApiError> {
    if screened(raw).any(is_hidden_char) {
        return Err(ApiError::BadRequest(
            "names cannot contain control or invisible characters".into(),
        ));
    }
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > max {
        return Err(ApiError::BadRequest(format!(
            "name must be 1 to {max} characters"
        )));
    }
    Ok(name.to_owned())
}

pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_looking_fillers_are_hidden_and_emoji_joiners_are_not() {
        assert!(
            first_hidden("\u{3164}", &[]).is_some(),
            "a Hangul filler looks like nothing"
        );
        assert!(first_hidden("a\u{2800}b", &[]).is_some());
        assert!(first_hidden("soft\u{00AD}hyphen", &[]).is_some());
        assert_eq!(first_hidden("👨\u{200D}👩\u{200D}👧 family", &[]), None);
        assert_eq!(first_hidden("🏳\u{FE0F}\u{200D}🌈", &[]), None);
        assert!(
            first_hidden("ad\u{200D}min", &[]).is_some(),
            "a joiner between letters is hidden"
        );
        assert_eq!(first_hidden("a\tb", &[]).as_deref(), Some("a tab"));
        assert_eq!(first_hidden("line\nline", &['\n']), None);
        assert_eq!(normalize_lines("a\r\nb"), "a\nb");
    }
}
