//! Heuristic self-healing locator ranking and unified diff patch generation.

use std::collections::HashSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use vector_dom::{
    synthesize_locators, ElementRef, PlaywrightLocator, SemanticNode, SemanticSnapshot,
};

use crate::error::AgentError;

/// Describes a Playwright locator that failed to resolve against the current page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokenLocator {
    /// Source file path containing the broken locator.
    pub file_path: String,
    /// 1-based line number where the locator appears.
    pub line: usize,
    /// Original parsed locator strategy.
    pub locator: PlaywrightLocator,
    /// Original TypeScript expression text.
    pub original_ts: String,
    /// Optional ARIA role hint extracted from the broken locator or context.
    pub role_hint: Option<String>,
    /// Optional label/placeholder/test-id hint extracted from the broken locator.
    pub label_hint: Option<String>,
    /// Optional accessible name or visible text hint extracted from the broken locator.
    pub text_hint: Option<String>,
}

impl BrokenLocator {
    /// Constructs a [`BrokenLocator`] by deriving hints directly from `locator`.
    pub fn from_locator(
        file_path: impl Into<String>,
        line: usize,
        locator: PlaywrightLocator,
    ) -> Self {
        let original_ts = locator.to_playwright_ts();
        let (role_hint, label_hint, text_hint) = match &locator {
            PlaywrightLocator::Role { role, name, .. } => {
                (Some(role.clone()), None, name.clone())
            }
            PlaywrightLocator::Label { text, .. } => (None, Some(text.clone()), Some(text.clone())),
            PlaywrightLocator::TestId { test_id } => {
                (None, Some(test_id.clone()), Some(test_id.clone()))
            }
            PlaywrightLocator::Placeholder { text, .. } => {
                (None, Some(text.clone()), Some(text.clone()))
            }
            PlaywrightLocator::Text { text, .. } => (None, None, Some(text.clone())),
            PlaywrightLocator::Css { selector } => (None, None, Some(selector.clone())),
        };

        Self {
            file_path: file_path.into(),
            line,
            locator,
            original_ts,
            role_hint,
            label_hint,
            text_hint,
        }
    }
}

/// A ranked replacement locator candidate discovered in a fresh [`SemanticSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealProposal {
    /// Semantic element ref of the matched node.
    pub node_ref: ElementRef,
    /// Best synthesized Playwright locator for the matched node.
    pub locator: PlaywrightLocator,
    /// Rendered Playwright TypeScript expression.
    pub replacement_ts: String,
    /// Normalized heuristic confidence score in `[0.0, 1.0]`.
    pub score: f64,
    /// Short explanation of why this node was selected.
    pub reason: String,
}

/// A concrete self-healing patch pairing a [`BrokenLocator`] with a [`HealProposal`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealPatch {
    /// The original broken locator.
    pub broken: BrokenLocator,
    /// The chosen replacement proposal.
    pub proposal: HealProposal,
    /// Unified diff showing the suggested replacement.
    pub unified_diff: String,
}

/// Ranks candidate replacement locators from `snapshot` using role, label, and text similarity.
pub fn propose_heals(
    broken: &BrokenLocator,
    snapshot: &SemanticSnapshot,
    max_proposals: usize,
) -> Vec<HealProposal> {
    if max_proposals == 0 {
        return Vec::new();
    }

    let mut proposals = Vec::new();

    for node in &snapshot.nodes {
        let (score, reason) = score_node(broken, node);
        if score <= 0.15 {
            continue;
        }

        let Some(best_locator) = synthesize_locators(node).into_iter().next() else {
            continue;
        };

        let replacement_ts = best_locator.to_playwright_ts();
        proposals.push(HealProposal {
            node_ref: node.ref_id.clone(),
            locator: best_locator,
            replacement_ts,
            score,
            reason,
        });
    }

    proposals.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.locator.priority().cmp(&b.locator.priority()))
            .then_with(|| a.node_ref.cmp(&b.node_ref))
    });
    proposals.truncate(max_proposals);
    proposals
}

/// Selects the highest-scoring replacement locator meeting `min_score` and builds a [`HealPatch`].
pub fn heal_locator(
    broken: &BrokenLocator,
    snapshot: &SemanticSnapshot,
    min_score: f64,
) -> Result<HealPatch, AgentError> {
    let best = propose_heals(broken, snapshot, 1)
        .into_iter()
        .next()
        .ok_or_else(|| {
            AgentError::NoCandidates(format!(
                "no candidates matched '{}' in snapshot '{}'",
                broken.original_ts, snapshot.url
            ))
        })?;

    if best.score < min_score {
        return Err(AgentError::NoCandidates(format!(
            "best candidate score {:.2} is below minimum threshold {:.2}",
            best.score, min_score
        )));
    }

    let unified_diff = format_unified_diff(
        &broken.file_path,
        broken.line,
        &broken.original_ts,
        &best.replacement_ts,
    );

    Ok(HealPatch {
        broken: broken.clone(),
        proposal: best,
        unified_diff,
    })
}

/// Formats a unified diff replacing `old_text` with `new_text` starting at `line` (1-based).
pub fn format_unified_diff(file_path: &str, line: usize, old_text: &str, new_text: &str) -> String {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    let old_count = old_lines.len();
    let new_count = new_lines.len();

    let mut diff = String::new();
    let _ = writeln!(diff, "--- a/{file_path}");
    let _ = writeln!(diff, "+++ b/{file_path}");
    let _ = writeln!(diff, "@@ -{line},{old_count} +{line},{new_count} @@");

    for old_line in old_lines {
        let _ = writeln!(diff, "-{old_line}");
    }
    for new_line in new_lines {
        let _ = writeln!(diff, "+{new_line}");
    }

    diff
}

fn score_node(broken: &BrokenLocator, node: &SemanticNode) -> (f64, String) {
    let mut weighted_sum = 0.0;
    let mut total_weight = 0.0;
    let mut reasons = Vec::new();

    if let Some(role_hint) = broken.role_hint.as_deref() {
        let role_score = score_role(role_hint, node.role.as_str());
        weighted_sum += role_score * 0.35;
        total_weight += 0.35;
        if role_score >= 0.99 {
            reasons.push("exact role match");
        } else if role_score >= 0.5 {
            reasons.push("compatible role");
        }
    }

    if let Some(label_hint) = broken.label_hint.as_deref() {
        let label_score = best_similarity(
            label_hint,
            [
                node.label.as_deref(),
                node.placeholder.as_deref(),
                node.test_id.as_deref(),
                Some(node.name.as_str()),
            ],
        );
        weighted_sum += label_score * 0.45;
        total_weight += 0.45;
        if label_score >= 0.95 {
            reasons.push("exact label match");
        } else if label_score >= 0.55 {
            reasons.push("similar label");
        }
    }

    if let Some(text_hint) = broken.text_hint.as_deref() {
        let text_score = best_similarity(
            text_hint,
            [
                Some(node.name.as_str()),
                node.label.as_deref(),
                node.placeholder.as_deref(),
                node.description.as_deref(),
                node.value.as_deref(),
            ],
        );
        weighted_sum += text_score * 0.35;
        total_weight += 0.35;
        if text_score >= 0.95 {
            reasons.push("exact text match");
        } else if text_score >= 0.55 {
            reasons.push("similar text");
        }
    }

    if total_weight == 0.0 {
        return (0.0, "no hints available".to_string());
    }

    let score = (weighted_sum / total_weight).clamp(0.0, 1.0);
    let reason = if reasons.is_empty() {
        "weak heuristic match".to_string()
    } else {
        reasons.join(", ")
    };

    (score, reason)
}

fn score_role(target: &str, candidate: &str) -> f64 {
    let t = normalize(target);
    let c = normalize(candidate);
    if t.is_empty() || c.is_empty() {
        return 0.0;
    }
    if t == c {
        return 1.0;
    }

    let input_like = ["textbox", "searchbox", "combobox", "spinbutton"];
    let action_like = ["button", "link", "menuitem", "tab"];

    if (input_like.contains(&t.as_str()) && input_like.contains(&c.as_str()))
        || (action_like.contains(&t.as_str()) && action_like.contains(&c.as_str()))
    {
        return 0.5;
    }

    0.0
}

fn best_similarity<'a, I>(target: &str, candidates: I) -> f64
where
    I: IntoIterator<Item = Option<&'a str>>,
{
    let mut best = 0.0_f64;
    for candidate in candidates.into_iter().flatten() {
        let sim = string_similarity(target, candidate);
        if sim > best {
            best = sim;
        }
    }
    best
}

fn string_similarity(a: &str, b: &str) -> f64 {
    let na = normalize(a);
    let nb = normalize(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    if na.contains(&nb) || nb.contains(&na) {
        return 0.85;
    }

    let jaccard = token_jaccard(&na, &nb);
    let lev = normalized_levenshtein(&na, &nb);
    jaccard.max(lev)
}

fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn token_jaccard(a: &str, b: &str) -> f64 {
    let set_a: HashSet<&str> = a.split_whitespace().collect();
    let set_b: HashSet<&str> = b.split_whitespace().collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let intersection = set_a.intersection(&set_b).count();
    let union = set_a.union(&set_b).count();
    if union == 0 {
        return 0.0;
    }
    usize_to_f64(intersection) / usize_to_f64(union)
}

fn normalized_levenshtein(a: &str, b: &str) -> f64 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let max_len = a_chars.len().max(b_chars.len());
    if max_len == 0 {
        return 1.0;
    }
    let dist = levenshtein_distance(&a_chars, &b_chars);
    1.0 - (usize_to_f64(dist) / usize_to_f64(max_len))
}

fn levenshtein_distance(a: &[char], b: &[char]) -> usize {
    let b_len = b.len();
    let mut prev: Vec<usize> = (0..=b_len).collect();
    let mut curr = vec![0; b_len + 1];

    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let delete = prev[j + 1] + 1;
            let insert = curr[j] + 1;
            let substitute = prev[j] + cost;
            curr[j + 1] = delete.min(insert).min(substitute);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[b_len]
}

#[allow(clippy::cast_precision_loss)]
fn usize_to_f64(value: usize) -> f64 {
    value as f64
}
