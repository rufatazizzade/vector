//! Ranked candidate evidence and ambiguity safeguards for `vector heal`.

use serde::{Deserialize, Serialize};
use vector_dom::SemanticSnapshot;

use crate::heal::{propose_heals, BrokenLocator, HealProposal};

/// Default minimum score gap between #1 and #2 candidates before flagging ambiguity.
pub const DEFAULT_AMBIGUITY_MARGIN: f64 = 0.10;

/// Structured evidence explaining why a healing replacement was chosen (and when
/// human review should take extra care).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealEvidence {
    pub file_path: String,
    pub line: usize,
    pub original_ts: String,
    pub chosen: Option<HealProposal>,
    pub alternatives: Vec<HealProposal>,
    pub margin: Option<f64>,
    pub ambiguous: bool,
}

impl HealEvidence {
    /// Ranks up to `max_candidates` replacements from `snapshot` and computes ambiguity metadata.
    pub fn from_snapshot(
        broken: &BrokenLocator,
        snapshot: &SemanticSnapshot,
        max_candidates: usize,
        ambiguity_margin: f64,
    ) -> Self {
        let mut ranked = propose_heals(broken, snapshot, max_candidates.max(1));
        let chosen = if ranked.is_empty() {
            None
        } else {
            Some(ranked.remove(0))
        };
        let margin = match (&chosen, ranked.first()) {
            (Some(top), Some(runner_up)) => Some((top.score - runner_up.score).max(0.0)),
            _ => None,
        };
        let ambiguous = margin.is_some_and(|m| m < ambiguity_margin);
        Self {
            file_path: broken.file_path.clone(),
            line: broken.line,
            original_ts: broken.original_ts.clone(),
            chosen,
            alternatives: ranked,
            margin,
            ambiguous,
        }
    }

    /// Formats a PR-friendly Markdown evidence summary including ranked candidates.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "### Heal Evidence — `{}:{}`\n\n- **Broken:** `{}`\n",
            self.file_path, self.line, self.original_ts
        );
        if self.ambiguous {
            if let Some(m) = self.margin {
                out.push_str(&format!(
                    "\n> **Warning:** Ambiguous match (score margin `{m:.3}` between #1 and #2). Please verify manually before merging.\n"
                ));
            }
        }
        let Some(chosen) = &self.chosen else {
            out.push_str("\nNo replacement candidates found.\n");
            return out;
        };
        out.push_str(
            "\n| Rank | Score | Ref | Replacement | Reason |\n| --- | --- | --- | --- | --- |\n",
        );
        let escape = |s: &str| s.replace('|', "\\|").replace('\n', " ");
        out.push_str(&format!(
            "| 1 (chosen) | `{:.3}` | `{}` | `{}` | {} |\n",
            chosen.score,
            chosen.node_ref.as_str(),
            escape(&chosen.replacement_ts),
            escape(&chosen.reason)
        ));
        for (i, alt) in self.alternatives.iter().enumerate() {
            out.push_str(&format!(
                "| {} | `{:.3}` | `{}` | `{}` | {} |\n",
                i + 2,
                alt.score,
                alt.node_ref.as_str(),
                escape(&alt.replacement_ts),
                escape(&alt.reason)
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vector_dom::{BoundingBox, PlaywrightLocator, RawNodeInput, SnapshotBuilder};

    fn btn(id: i64, name: &str) -> RawNodeInput {
        RawNodeInput {
            backend_node_id: id,
            frame_id: "f1".to_string(),
            role: "button".to_string(),
            name: name.to_string(),
            bbox: Some(BoundingBox::new(0.0, 0.0, 100.0, 32.0)),
            ..RawNodeInput::default()
        }
    }

    #[test]
    fn flags_ambiguous_match_when_top_candidates_are_close() {
        let mut b = SnapshotBuilder::new("https://example.com", "Pay", "f1");
        b.push_node(btn(1, "Pay now"));
        b.push_node(btn(2, "Pay now"));
        let snap = b.build();

        let broken = BrokenLocator::from_locator(
            "tests/pay.spec.ts",
            8,
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Pay now".to_string()),
                exact: true,
            },
        );

        let ev = HealEvidence::from_snapshot(&broken, &snap, 3, DEFAULT_AMBIGUITY_MARGIN);
        assert!(ev.chosen.is_some());
        assert_eq!(ev.alternatives.len(), 1);
        assert!(ev.ambiguous);
        let md = ev.to_markdown();
        assert!(md.contains("Ambiguous match"));
        assert!(md.contains("1 (chosen)"));
    }

    #[test]
    fn unambiguous_match_renders_clean_table() {
        let mut b = SnapshotBuilder::new("https://example.com", "Checkout", "f1");
        b.push_node(btn(1, "Proceed to payment"));
        b.push_node(btn(2, "Cancel order"));
        let snap = b.build();

        let broken = BrokenLocator::from_locator(
            "tests/checkout.spec.ts",
            7,
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Continue to payment".to_string()),
                exact: false,
            },
        );

        let ev = HealEvidence::from_snapshot(&broken, &snap, 3, DEFAULT_AMBIGUITY_MARGIN);
        assert!(!ev.ambiguous);
        let md = ev.to_markdown();
        assert!(md.contains("Proceed to payment"));
        assert!(!md.contains("Ambiguous match"));
    }
}
