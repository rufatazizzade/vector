//! Snapshot diffing and compact delta formatting.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::format::format_node;
use crate::model::{ElementRef, SemanticNode, SemanticSnapshot};

/// A single difference between two [`SemanticSnapshot`] instances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NodeChange {
    /// A node appeared in the newer snapshot.
    Added(SemanticNode),
    /// A node disappeared from the newer snapshot.
    Removed(SemanticNode),
    /// A field on an existing node changed between snapshots.
    Changed {
        /// Element reference of the modified node.
        ref_id: ElementRef,
        /// Name of the modified field.
        field: String,
        /// Previous serialized value.
        before: String,
        /// New serialized value.
        after: String,
    },
}

/// Structured diff between two snapshots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    /// Generation of the baseline snapshot.
    pub from_generation: u64,
    /// Generation of the target snapshot.
    pub to_generation: u64,
    /// Changed page URL `(before, after)`, if any.
    pub url_changed: Option<(String, String)>,
    /// Changed page title `(before, after)`, if any.
    pub title_changed: Option<(String, String)>,
    /// Ordered list of node-level changes.
    pub changes: Vec<NodeChange>,
}

impl SnapshotDiff {
    /// Returns `true` if there are no URL, title, or node changes.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.url_changed.is_none() && self.title_changed.is_none()
    }

    /// Number of added nodes.
    pub fn added_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| matches!(c, NodeChange::Added(_)))
            .count()
    }

    /// Number of removed nodes.
    pub fn removed_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| matches!(c, NodeChange::Removed(_)))
            .count()
    }

    /// Number of field-level modifications on existing nodes.
    pub fn changed_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| matches!(c, NodeChange::Changed { .. }))
            .count()
    }

    /// Renders the diff as compact `+`/`-`/`~` lines suitable for LLM prompts.
    pub fn format_compact(&self) -> String {
        if self.is_empty() {
            return "(no changes)".to_string();
        }

        let mut out = String::new();

        if let Some((old, new)) = &self.url_changed {
            let _ = writeln!(out, "~ url: \"{old}\" -> \"{new}\"");
        }

        if let Some((old, new)) = &self.title_changed {
            let _ = writeln!(out, "~ title: \"{old}\" -> \"{new}\"");
        }

        for change in &self.changes {
            match change {
                NodeChange::Added(node) => {
                    let _ = writeln!(out, "+ {}", format_node(node));
                }
                NodeChange::Removed(node) => {
                    let _ = writeln!(out, "- {}", format_node(node));
                }
                NodeChange::Changed {
                    ref_id,
                    field,
                    before,
                    after,
                } => {
                    let _ = writeln!(
                        out,
                        "~ [{}] {field}: \"{before}\" -> \"{after}\"",
                        ref_id.short_id()
                    );
                }
            }
        }

        if out.ends_with('\n') {
            out.pop();
        }

        out
    }
}

/// Computes the deterministic diff between two [`SemanticSnapshot`] instances.
pub fn diff_snapshots(before: &SemanticSnapshot, after: &SemanticSnapshot) -> SnapshotDiff {
    let url_changed = if before.url == after.url {
        None
    } else {
        Some((before.url.clone(), after.url.clone()))
    };

    let title_changed = if before.title == after.title {
        None
    } else {
        Some((before.title.clone(), after.title.clone()))
    };

    let before_map: BTreeMap<&ElementRef, &SemanticNode> =
        before.nodes.iter().map(|n| (&n.ref_id, n)).collect();
    let after_map: BTreeMap<&ElementRef, &SemanticNode> =
        after.nodes.iter().map(|n| (&n.ref_id, n)).collect();

    let mut changes = Vec::new();

    for (ref_id, old_node) in &before_map {
        match after_map.get(ref_id) {
            None => changes.push(NodeChange::Removed((*old_node).clone())),
            Some(new_node) => diff_node_fields(old_node, new_node, &mut changes),
        }
    }

    for (ref_id, new_node) in &after_map {
        if !before_map.contains_key(ref_id) {
            changes.push(NodeChange::Added((*new_node).clone()));
        }
    }

    SnapshotDiff {
        from_generation: before.generation,
        to_generation: after.generation,
        url_changed,
        title_changed,
        changes,
    }
}

fn diff_node_fields(before: &SemanticNode, after: &SemanticNode, out: &mut Vec<NodeChange>) {
    let ref_id = &before.ref_id;

    if before.role != after.role {
        push_change(
            out,
            ref_id,
            "role",
            before.role.as_str(),
            after.role.as_str(),
        );
    }
    if before.name != after.name {
        push_change(out, ref_id, "name", &before.name, &after.name);
    }
    if before.value != after.value {
        push_opt_change(
            out,
            ref_id,
            "value",
            before.value.as_deref(),
            after.value.as_deref(),
        );
    }
    if before.state.enabled != after.state.enabled {
        push_change(
            out,
            ref_id,
            "enabled",
            bool_str(before.state.enabled),
            bool_str(after.state.enabled),
        );
    }
    if before.state.focused != after.state.focused {
        push_change(
            out,
            ref_id,
            "focused",
            bool_str(before.state.focused),
            bool_str(after.state.focused),
        );
    }
    if before.state.checked != after.state.checked {
        push_opt_bool_change(
            out,
            ref_id,
            "checked",
            before.state.checked,
            after.state.checked,
        );
    }
    if before.state.selected != after.state.selected {
        push_opt_bool_change(
            out,
            ref_id,
            "selected",
            before.state.selected,
            after.state.selected,
        );
    }
    if before.state.expanded != after.state.expanded {
        push_opt_bool_change(
            out,
            ref_id,
            "expanded",
            before.state.expanded,
            after.state.expanded,
        );
    }
    if before.state.required != after.state.required {
        push_change(
            out,
            ref_id,
            "required",
            bool_str(before.state.required),
            bool_str(after.state.required),
        );
    }
    if before.state.readonly != after.state.readonly {
        push_change(
            out,
            ref_id,
            "readonly",
            bool_str(before.state.readonly),
            bool_str(after.state.readonly),
        );
    }
    if before.state.invalid != after.state.invalid {
        push_change(
            out,
            ref_id,
            "invalid",
            bool_str(before.state.invalid),
            bool_str(after.state.invalid),
        );
    }
    if before.placeholder != after.placeholder {
        push_opt_change(
            out,
            ref_id,
            "placeholder",
            before.placeholder.as_deref(),
            after.placeholder.as_deref(),
        );
    }
    if before.description != after.description {
        push_opt_change(
            out,
            ref_id,
            "description",
            before.description.as_deref(),
            after.description.as_deref(),
        );
    }
    if before.href != after.href {
        push_opt_change(
            out,
            ref_id,
            "href",
            before.href.as_deref(),
            after.href.as_deref(),
        );
    }
}

fn push_change(
    out: &mut Vec<NodeChange>,
    ref_id: &ElementRef,
    field: &str,
    before: &str,
    after: &str,
) {
    out.push(NodeChange::Changed {
        ref_id: ref_id.clone(),
        field: field.to_string(),
        before: before.to_string(),
        after: after.to_string(),
    });
}

fn push_opt_change(
    out: &mut Vec<NodeChange>,
    ref_id: &ElementRef,
    field: &str,
    before: Option<&str>,
    after: Option<&str>,
) {
    push_change(
        out,
        ref_id,
        field,
        before.unwrap_or(""),
        after.unwrap_or(""),
    );
}

fn push_opt_bool_change(
    out: &mut Vec<NodeChange>,
    ref_id: &ElementRef,
    field: &str,
    before: Option<bool>,
    after: Option<bool>,
) {
    let b = before.map_or("none", bool_str);
    let a = after.map_or("none", bool_str);
    push_change(out, ref_id, field, b, a);
}

fn bool_str(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}
