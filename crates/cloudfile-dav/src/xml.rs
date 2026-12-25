//! Minimal namespace-tolerant XML helpers for the WebDAV subset we need.
//! Avoids a full parser dependency; only the first matching element and
//! tag-presence checks are required for PROPFIND/LOCK request bodies.

fn local_name(tag: &str) -> &str {
    tag.rsplit_once(':').map(|(_, local)| local).unwrap_or(tag)
}

struct Tag {
    closing: bool,
    self_closing: bool,
    local: String,
    start: usize,
    end: usize,
}

fn next_tag(body: &str, from: usize) -> Option<Tag> {
    let bytes = body.as_bytes();
    let mut index = from;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        if body[index..].starts_with("<?")
            || body[index..].starts_with("<!--")
            || body[index..].starts_with("<!")
        {
            let end = body[index..].find('>')?;
            index += end + 1;
            continue;
        }
        let mut cursor = index + 1;
        let mut quote: Option<u8> = None;
        while cursor < bytes.len() {
            let byte = bytes[cursor];
            match quote {
                Some(current) if byte == current => quote = None,
                Some(_) => {}
                None if byte == b'"' || byte == b'\'' => quote = Some(byte),
                None if byte == b'>' => break,
                None => {}
            }
            cursor += 1;
        }
        if cursor >= bytes.len() {
            return None;
        }
        let raw = body[index + 1..cursor].trim();
        let closing = raw.starts_with('/');
        let raw = if closing { raw[1..].trim_start() } else { raw };
        let self_closing = raw.ends_with('/');
        let raw = raw.trim_end_matches('/').trim_end();
        let name = raw
            .split(|ch: char| ch.is_whitespace())
            .next()
            .unwrap_or_default();
        return Some(Tag {
            closing,
            self_closing,
            local: local_name(name).to_ascii_lowercase(),
            start: index,
            end: cursor + 1,
        });
    }
    None
}

/// Return the inner XML of the first matching element (by local name).
pub fn first_element_inner(body: &str, wanted: &str) -> Option<String> {
    let wanted = wanted.to_ascii_lowercase();
    let mut depth = 0usize;
    let mut inner_start: Option<usize> = None;
    let mut cursor = 0usize;
    while let Some(tag) = next_tag(body, cursor) {
        cursor = tag.end;
        if tag.local != wanted {
            continue;
        }
        if tag.closing {
            if depth > 0 {
                depth -= 1;
                if depth == 0 {
                    let start = inner_start.take()?;
                    return Some(body[start..tag.start].to_owned());
                }
            }
        } else if tag.self_closing {
            if depth == 0 {
                return Some(String::new());
            }
        } else {
            if depth == 0 {
                inner_start = Some(tag.end);
            }
            depth += 1;
        }
    }
    None
}

/// Whether a non-closing element with the given local name appears.
pub fn has_element(body: &str, wanted: &str) -> bool {
    let wanted = wanted.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(tag) = next_tag(body, cursor) {
        cursor = tag.end;
        if !tag.closing && tag.local == wanted {
            return true;
        }
    }
    false
}

/// Plain text content of an element with XML tags removed (owner, description).
pub fn plain_text(fragment: &str) -> String {
    let mut text = String::new();
    let mut cursor = 0usize;
    while let Some(tag) = next_tag(fragment, cursor) {
        text.push_str(&fragment[cursor..tag.start]);
        cursor = tag.end;
    }
    if cursor < fragment.len() {
        text.push_str(&fragment[cursor..]);
    }
    let trimmed = text.trim();
    trimmed.to_owned()
}

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_owner_and_scope() {
        let body = r#"<d:lockinfo xmlns:d="DAV:"><d:lockscope><d:exclusive/></d:lockscope><d:locktype><d:write/></d:locktype><d:owner><d:href>alice</d:href></d:owner></d:lockinfo>"#;
        assert_eq!(
            first_element_inner(body, "owner").as_deref(),
            Some("<d:href>alice</d:href>")
        );
        assert_eq!(
            plain_text(&first_element_inner(body, "owner").unwrap()),
            "alice"
        );
        assert!(has_element(body, "exclusive"));
        assert!(!has_element(body, "shared"));
    }

    #[test]
    fn plain_text_handles_nested_tags() {
        assert_eq!(
            plain_text("<d:href>alice@example.test</d:href>"),
            "alice@example.test"
        );
        assert_eq!(plain_text("plain owner"), "plain owner");
    }
}
