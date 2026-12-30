//! Compact LLM-friendly rendering and token estimation helpers.

use std::fmt::Write as _;

use crate::model::{SemanticNode, SemanticSnapshot};

/// Renders a single [`SemanticNode`] into a compact single-line representation
/// such as `[e1] link "Sign in"`.
pub fn format_node(node: &SemanticNode) -> String {
    let mut out = format!("[{}] {}", node.ref_id.short_id(), node.role);

    if !node.name.is_empty() {
        let _ = write!(out, " \"{}\"", escape_display_quotes(&node.name));
    }

    if let Some(input_type) = node
        .input_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("text"))
    {
        let _ = write!(out, " type=\"{}\"", escape_display_quotes(input_type));
    }

    if let Some(placeholder) = node.placeholder.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = write!(
            out,
            " placeholder=\"{}\"",
            escape_display_quotes(placeholder)
        );
    }

    if let Some(value) = node.value.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(out, " value=\"{}\"", escape_display_quotes(value));
    }

    if let Some(href) = node.href.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = write!(out, " href=\"{}\"", escape_display_quotes(href));
    }

    let mut flags = Vec::new();
    if !node.state.enabled {
        flags.push("disabled".to_string());
    }
    if node.state.focused {
        flags.push("focused".to_string());
    }
    if let Some(checked) = node.state.checked {
        flags.push(if checked { "checked" } else { "unchecked" }.to_string());
    }
    if let Some(selected) = node.state.selected {
        flags.push(if selected { "selected" } else { "unselected" }.to_string());
    }
    if let Some(expanded) = node.state.expanded {
        flags.push(if expanded { "expanded" } else { "collapsed" }.to_string());
    }
    if node.state.required {
        flags.push("required".to_string());
    }
    if node.state.readonly {
        flags.push("readonly".to_string());
    }
    if node.state.invalid {
        flags.push("invalid".to_string());
    }
    if let Some(level) = node.state.level {
        flags.push(format!("level={level}"));
    }

    if !flags.is_empty() {
        let _ = write!(out, " [{}]", flags.join(", "));
    }

    out
}

/// Renders a full [`SemanticSnapshot`] with URL/title header and indented node lines.
pub fn format_snapshot(snapshot: &SemanticSnapshot) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "URL: {}", snapshot.url);
    let _ = writeln!(out, "Title: {}", snapshot.title);

    for node in &snapshot.nodes {
        for _ in 0..node.depth {
            out.push_str("  ");
        }
        out.push_str(&format_node(node));
        out.push('\n');
    }

    if out.ends_with('\n') {
        out.pop();
    }

    out
}

/// Estimates the LLM token count for rendered snapshot text using a 4-chars-per-token heuristic.
pub fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(4)
}

fn escape_display_quotes(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{RawNodeInput, SnapshotBuilder, SnapshotBuilderConfig};
    use crate::model::NodeState;

    #[test]
    fn format_node_renders_non_text_input_type_and_state_flags() {
        let mut builder = SnapshotBuilder::new("https://example.com", "Login", "f1")
            .with_config(SnapshotBuilderConfig::default());
        builder.extend_nodes(vec![
            RawNodeInput {
                backend_node_id: 1,
                frame_id: "f1".to_string(),
                role: "textbox".to_string(),
                name: "Password".to_string(),
                input_type: Some("password".to_string()),
                state: NodeState {
                    enabled: false,
                    required: true,
                    invalid: true,
                    ..NodeState::default()
                },
                visible: true,
                opacity: Some(1.0),
                ..RawNodeInput::default()
            },
            RawNodeInput {
                backend_node_id: 2,
                frame_id: "f1".to_string(),
                role: "textbox".to_string(),
                name: "Name".to_string(),
                input_type: Some("text".to_string()),
                visible: true,
                opacity: Some(1.0),
                ..RawNodeInput::default()
            },
        ]);
        let snap = builder.build();

        let rendered_pw = format_node(&snap.nodes[0]);
        assert!(rendered_pw.contains("type=\"password\""));
        assert!(rendered_pw.contains("[disabled, required, invalid]"));

        let rendered_plain = format_node(&snap.nodes[1]);
        assert!(!rendered_plain.contains("type="));
    }
}
