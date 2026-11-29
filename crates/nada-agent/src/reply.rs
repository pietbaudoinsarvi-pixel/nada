use crate::StudioAction;

#[derive(Clone, Debug, PartialEq)]
pub struct ChatOption {
    pub label: String,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProposedAction {
    pub label: String,
    pub action: StudioAction,
}

#[derive(Debug, Default, PartialEq)]
pub struct ParsedReply {
    pub text: String,
    pub options: Vec<ChatOption>,
    pub actions: Vec<ProposedAction>,
}

/// Extract interactive chips and keep the prose around them readable.
pub fn parse_reply_tags(raw: &str) -> ParsedReply {
    if !raw.contains('<') {
        return ParsedReply {
            text: raw.trim().to_owned(),
            ..Default::default()
        };
    }
    let lower = raw.to_ascii_lowercase();
    let mut parsed = ParsedReply::default();
    let mut copied = 0;
    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].find('<') {
        let start = cursor + offset;
        cursor = start + 1;
        let Some((name, attributes)) = ["nada-optie", "nada-actie"].into_iter().find_map(|name| {
            let rest = lower[cursor..].strip_prefix(name)?;
            rest.starts_with(|ch: char| ch.is_whitespace() || ch == '>')
                .then_some((name, cursor + name.len()))
        }) else {
            continue;
        };
        let Some((body_at, label)) = opening(raw, attributes) else {
            continue;
        };
        let closing = format!("</{name}");
        let Some((end, after)) = lower[body_at..]
            .match_indices(&closing)
            .find_map(|(at, tag)| {
                let end = body_at + at;
                let rest = &lower[end + tag.len()..];
                rest.trim_start()
                    .starts_with('>')
                    .then(|| (end, lower.len() - rest.trim_start().len() + 1))
            })
        else {
            continue;
        };
        let body = raw[body_at..end].trim();
        let action = if name == "nada-actie" {
            serde_json::from_str(body)
                .ok()
                .and_then(|input| crate::tools::studio_action(&input).ok())
                .map(|(action, _)| action)
        } else {
            None
        };
        // Let a following well-formed chip survive a missing closing tag.
        if action.is_none() && lower[body_at..end].contains("<nada-") {
            continue;
        }
        if !label.is_empty() && !body.is_empty() {
            if name == "nada-optie" {
                parsed.options.push(ChatOption {
                    label: label.into(),
                    prompt: body.into(),
                });
            } else if let Some(action) = action {
                parsed.actions.push(ProposedAction {
                    label: label.into(),
                    action,
                });
            }
        }
        let prose = &raw[copied..start];
        parsed.text.push_str(prose);
        // Join inline prose across a chip without leaving double spaces.
        let remaining = &raw[after..];
        copied = if parsed.text.ends_with([' ', '\t']) {
            raw.len() - remaining.trim_start_matches([' ', '\t']).len()
        } else {
            after
        };
        cursor = copied;
    }
    parsed.text.push_str(&raw[copied..]);
    // Remove empty lines left by consecutive tag-only lines while preserving paragraphs.
    parsed.text = parsed
        .text
        .trim()
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    while parsed.text.contains("\n\n\n") {
        parsed.text = parsed.text.replace("\n\n\n", "\n\n");
    }
    parsed
}

fn opening(raw: &str, attributes: usize) -> Option<(usize, &str)> {
    let start = raw[attributes..].trim_start();
    let attr = start.get(..5)?;
    if !attr.eq_ignore_ascii_case("label") {
        return None;
    }
    let value = start[5..].trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|ch| matches!(ch, '\'' | '"'))?;
    let (label, remainder) = value[1..].split_once(quote)?;
    let body = remainder.trim_start().strip_prefix('>')?;
    Some((raw.len() - body.len(), label.trim()))
}
