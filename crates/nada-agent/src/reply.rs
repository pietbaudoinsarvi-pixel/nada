use crate::StudioAction;
use nada_core::{GuidePlan, PlanWorkform};
use serde::Deserialize;
use serde_json::Value;
use std::ops::Range;

/// A Guide workform to offer the musician in the conversation.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideModule {
    pub workform: PlanWorkform,
    pub role: Option<String>,
    pub offer: Option<String>,
}

impl GuideModule {
    pub(crate) fn validate(&self, plan: Option<&GuidePlan>) -> crate::Result<()> {
        if self
            .offer
            .as_deref()
            .is_some_and(|text| text.contains('\u{2014}'))
        {
            return Err("module.offer: gebruik tekst zonder lange gedachtestreepjes".into());
        }
        if let Some(plan) = plan.filter(|plan| !plan.roles.is_empty()) {
            let valid = match &self.role {
                Some(id) => plan.roles.iter().any(|role| role.id == *id),
                None => self.workform != PlanWorkform::Sound,
            };
            if !valid {
                return Err("module.role: kies het id van een partij in dit plan".into());
            }
        }
        Ok(())
    }
}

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
    parse_tags(raw, |body, _| StudioAction::parse_json(body).ok())
}

/// Join provider text blocks before resolving module offers and storing the turn.
pub(crate) fn finish_reply_text<'a>(
    content: &mut Vec<Value>,
    current_plan: impl FnMut() -> Option<&'a GuidePlan>,
) -> String {
    let mut answer = content
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if remove_unresolved_module_tags(&mut answer, current_plan) {
        let mut text = (!answer.trim().is_empty()).then(|| Value::String(answer.clone()));
        content.retain_mut(|block| {
            if block["type"] != "text" {
                return true;
            }
            let Some(text) = text.take() else {
                return false;
            };
            block["text"] = text;
            true
        });
    }
    answer
}

fn remove_unresolved_module_tags<'a>(
    raw: &mut String,
    mut current_plan: impl FnMut() -> Option<&'a GuidePlan>,
) -> bool {
    let mut invalid = Vec::new();
    parse_tags(raw, |body, range| {
        let action = StudioAction::parse_json(body).ok()?;
        if let Some(module) = &action.module
            && action.plan.is_none()
            && module.validate(current_plan()).is_err()
        {
            invalid.push(range);
            return None;
        }
        Some(action)
    });
    let changed = !invalid.is_empty();
    for range in invalid.into_iter().rev() {
        raw.replace_range(range, "");
    }
    changed
}

fn parse_tags(
    raw: &str,
    mut decode_action: impl FnMut(&str, Range<usize>) -> Option<StudioAction>,
) -> ParsedReply {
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
            decode_action(body, start..after)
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
            let label = match (label, &action.plan, &action.masters) {
                ("", Some(_), _) => "Zet mijn plan klaar",
                ("", _, Some(masters)) if masters.is_empty() => "Wis de meesters",
                ("", _, Some(_)) => "Zet deze meesters aan",
                (label, _, _) => label,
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
