use crate::StudioAction;
use serde::Deserialize;

/// A set of cockpit controls to audition together, with an optional answer to send.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CockpitAction {
    pub soul: Option<String>,
    pub timbre: Option<String>,
    pub key: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub e8_root: Option<u8>,
    pub fx_memory: Option<bool>,
    pub fx_erosion: Option<bool>,
    pub fx_mirror: Option<bool>,
    pub fx_gravity: Option<bool>,
    pub warmth: Option<f64>,
    pub grit: Option<f64>,
    pub space: Option<f64>,
    #[serde(alias = "antwoord")]
    pub reply: Option<String>,
}

impl StudioAction {
    /// Decode and validate the same action accepted by `control_studio` and reply tags.
    pub fn parse_json(input: &str) -> crate::Result<Self> {
        let input = serde_json::from_str(input).map_err(|error| format!("action: {error}"))?;
        crate::tools::studio_action(&input).map(|(action, _)| action)
    }

    /// Commit the plan and its explicit musical agreements as one project revision.
    pub fn apply_plan(&self, dir: &std::path::Path) -> crate::Result<bool> {
        let plan = self.plan.as_ref().ok_or("plan: expected a GuidePlan")?;
        let mut draft = crate::project::Draft::open(dir)?;
        draft.set_plan(plan)?;
        draft.commit()
    }
}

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
            text: plain_text(raw.trim()),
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
        let valid_open = opening(raw, attributes);
        let (body_at, label) = match valid_open {
            Some(opening) => opening,
            None if name == "nada-actie" => (attributes, ""),
            None => continue,
        };
        let closing = format!("</{name}");
        let is_action = name == "nada-actie";
        let Some((end, after)) = closing_tag(
            &lower[body_at..],
            &closing,
            is_action && valid_open.is_some(),
        ) else {
            if is_action {
                // An unfinished action has no safe boundary for its JSON payload.
                parsed.text.push_str(&raw[copied..start]);
                copied = raw.len();
                break;
            }
            continue;
        };
        let (end, after) = (body_at + end, body_at + after);
        let body = raw[body_at..end].trim();
        let action = if is_action && valid_open.is_some() {
            StudioAction::parse_json(body).ok()
        } else {
            None
        };
        // Let a following well-formed chip survive a missing closing tag.
        if !is_action && lower[body_at..end].contains("<nada-") {
            continue;
        }
        if name == "nada-optie" && !label.is_empty() && !body.is_empty() {
            parsed.options.push(ChatOption {
                label: plain_text(label),
                prompt: plain_text(body),
            });
        } else if let Some(action) = action {
            let label = if label.is_empty() && action.plan.is_some() {
                "Zet mijn plan klaar"
            } else {
                label
            };
            if !label.is_empty() {
                parsed.actions.push(ProposedAction {
                    label: plain_text(label),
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
    parsed.text = plain_text(&parsed.text);
    parsed
}

fn closing_tag(body: &str, closing: &str, json: bool) -> Option<(usize, usize)> {
    let mut bytes = body.bytes().enumerate();
    let mut quoted = false;
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' if json => quoted = !quoted,
            b'<' if !quoted => {
                if let Some(rest) = body[at..].strip_prefix(closing).map(str::trim_start)
                    && rest.starts_with('>')
                {
                    return Some((at, body.len() - rest.len() + 1));
                }
            }
            _ => {}
        }
    }
    None
}

fn plain_text(text: &str) -> String {
    text.replace(" \u{2014} ", ", ").replace('\u{2014}', " ")
}

fn opening(raw: &str, attributes: usize) -> Option<(usize, &str)> {
    let start = raw[attributes..].trim_start();
    if let Some(body) = start.strip_prefix('>') {
        return Some((raw.len() - body.len(), ""));
    }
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
