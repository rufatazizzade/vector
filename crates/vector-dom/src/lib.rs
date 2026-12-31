//! Semantic DOM representation, pruning, ref assignment, diffing, locator synthesis,
//! and compact LLM-friendly formatting for Vector.

pub mod builder;
pub mod diff;
pub mod error;
pub mod format;
pub mod locator;
pub mod model;

pub use builder::{RawNodeInput, SnapshotBuilder, SnapshotBuilderConfig};
pub use diff::{diff_snapshots, NodeChange, SnapshotDiff};
pub use error::DomError;
pub use format::{estimate_tokens, format_node, format_snapshot};
pub use locator::{escape_ts_string, synthesize_locators, PlaywrightLocator};
pub use model::{
    BoundingBox, ElementRef, FrameId, NodeState, NodeTarget, SemanticNode, SemanticRole,
    SemanticSnapshot, SnapshotMode,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_node(backend_node_id: i64, role: &str, name: &str) -> RawNodeInput {
        RawNodeInput {
            backend_node_id,
            frame_id: "frame-1".to_string(),
            role: role.to_string(),
            name: name.to_string(),
            bbox: Some(BoundingBox::new(10.0, 20.0, 100.0, 32.0)),
            ..RawNodeInput::default()
        }
    }

    #[test]
    fn element_ref_validation_and_display() {
        let r = ElementRef::from_index(1);
        assert_eq!(r.as_str(), "@e1");
        assert_eq!(r.short_id(), "e1");
        assert_eq!(r.to_string(), "@e1");
        assert!(r.is_valid());

        assert!(ElementRef::new("@e42").is_valid());
        assert!(!ElementRef::new("@e0").is_valid());
        assert!(!ElementRef::new("@e").is_valid());
        assert!(!ElementRef::new("e1").is_valid());
        assert!(!ElementRef::new("@e1a").is_valid());
    }

    #[test]
    fn builder_prunes_invisible_clipped_zero_size_and_decorative() {
        let mut builder = SnapshotBuilder::new("https://example.com", "Example", "frame-1")
            .with_viewport(BoundingBox::new(0.0, 0.0, 1280.0, 720.0));

        // Kept
        builder.push_node(raw_node(1, "button", "  Sign in  "));

        // Pruned: invisible
        let mut invisible = raw_node(2, "button", "Hidden");
        invisible.visible = false;
        builder.push_node(invisible);

        // Pruned: aria-hidden
        let mut aria_hidden = raw_node(3, "link", "Secret");
        aria_hidden.aria_hidden = true;
        builder.push_node(aria_hidden);

        // Pruned: zero opacity
        let mut transparent = raw_node(4, "button", "Ghost");
        transparent.opacity = Some(0.0);
        builder.push_node(transparent);

        // Pruned: explicitly clipped
        let mut clipped = raw_node(5, "button", "Clipped");
        clipped.clipped = true;
        builder.push_node(clipped);

        // Pruned: outside viewport
        let mut offscreen = raw_node(6, "link", "Offscreen");
        offscreen.bbox = Some(BoundingBox::new(2000.0, 2000.0, 100.0, 30.0));
        builder.push_node(offscreen);

        // Pruned: zero size
        let mut zero = raw_node(7, "button", "Zero");
        zero.bbox = Some(BoundingBox::new(10.0, 10.0, 0.0, 30.0));
        builder.push_node(zero);

        // Pruned: decorative role
        builder.push_node(raw_node(8, "presentation", "Spacer"));
        builder.push_node(raw_node(9, "none", "Decorator"));

        // Pruned: decorative unnamed image
        builder.push_node(raw_node(10, "img", ""));

        // Pruned: empty generic container
        builder.push_node(raw_node(11, "generic", "   "));

        // Pruned: AX ignored
        let mut ignored = raw_node(12, "button", "Ignored");
        ignored.ignored = true;
        builder.push_node(ignored);

        // Kept
        let mut kept_link = raw_node(13, "link", "Docs");
        kept_link.session_id = Some("sess-1".to_string());
        builder.push_node(kept_link);

        let snap = builder.build();
        assert_eq!(snap.node_count(), 2);
        assert_eq!(snap.nodes[0].ref_id, ElementRef::new("@e1"));
        assert_eq!(snap.nodes[0].name, "Sign in");
        assert_eq!(snap.nodes[0].target.backend_node_id, 1);

        assert_eq!(snap.nodes[1].ref_id, ElementRef::new("@e2"));
        assert_eq!(snap.nodes[1].name, "Docs");
        assert_eq!(
            snap.resolve_ref(&ElementRef::new("@e2")),
            Some(&NodeTarget {
                backend_node_id: 13,
                frame_id: "frame-1".to_string(),
                session_id: Some("sess-1".to_string()),
            })
        );
    }

    #[test]
    fn builder_assigns_deterministic_refs() {
        let build_once = || {
            let mut b = SnapshotBuilder::new("https://example.com", "Test", "main");
            b.push_node(raw_node(101, "heading", "Welcome"));
            b.push_node(raw_node(102, "textbox", "Email"));
            b.push_node(raw_node(103, "button", "Submit"));
            b.build()
        };

        let s1 = build_once();
        let s2 = build_once();
        assert_eq!(s1, s2);
        assert_eq!(s1.nodes[0].ref_id.as_str(), "@e1");
        assert_eq!(s1.nodes[1].ref_id.as_str(), "@e2");
        assert_eq!(s1.nodes[2].ref_id.as_str(), "@e3");
    }

    #[test]
    fn diff_detects_added_removed_value_and_enabled_changes() {
        let mut b1 = SnapshotBuilder::new("https://example.com/login", "Login", "frame-1")
            .with_generation(1);
        let mut email = raw_node(1, "textbox", "Email");
        email.value = Some("a@b.com".to_string());
        b1.push_node(email);

        let submit = raw_node(2, "button", "Submit");
        b1.push_node(submit);

        let before = b1.build();

        let mut b2 = SnapshotBuilder::new("https://example.com/login", "Login", "frame-1")
            .with_generation(2);
        let mut email2 = raw_node(1, "textbox", "Email");
        email2.value = Some("user@example.com".to_string());
        b2.push_node(email2);

        let mut submit2 = raw_node(2, "button", "Submit");
        submit2.state.enabled = false;
        b2.push_node(submit2);

        let toast = raw_node(3, "alert", "Invalid password");
        b2.push_node(toast);

        let after = b2.build();
        let diff = diff_snapshots(&before, &after);

        assert!(!diff.is_empty());
        assert_eq!(diff.added_count(), 1);
        assert_eq!(diff.removed_count(), 0);
        assert_eq!(diff.changed_count(), 2);

        let text = diff.format_compact();
        assert!(text.contains("~ [e1] value: \"a@b.com\" -> \"user@example.com\""));
        assert!(text.contains("~ [e2] enabled: \"true\" -> \"false\""));
        assert!(text.contains("+ [e3] alert \"Invalid password\""));

        // Removing a node
        let mut b3 = SnapshotBuilder::new("https://example.com/login", "Login", "frame-1")
            .with_generation(3);
        let mut email3 = raw_node(1, "textbox", "Email");
        email3.value = Some("user@example.com".to_string());
        b3.push_node(email3);
        let after_remove = b3.build();

        let diff_remove = diff_snapshots(&before, &after_remove);
        assert_eq!(diff_remove.removed_count(), 1);
        assert!(diff_remove
            .format_compact()
            .contains("- [e2] button \"Submit\""));

        // Identical snapshots produce empty diff
        let empty = diff_snapshots(&before, &before);
        assert!(empty.is_empty());
        assert_eq!(empty.format_compact(), "(no changes)");
    }

    #[test]
    fn playwright_locator_ranking_and_escaping() {
        let mut b = SnapshotBuilder::new("https://example.com", "Form", "frame-1");
        let mut input = raw_node(1, "textbox", "O'Brien's \"Email\"");
        input.label = Some("User's Email".to_string());
        input.test_id = Some("email-input".to_string());
        input.placeholder = Some("you@example.com".to_string());
        input.css_selector = Some("input[name='email']".to_string());
        b.push_node(input);

        let snap = b.build();
        let node = &snap.nodes[0];
        let locators = synthesize_locators(node);

        assert_eq!(locators.len(), 5);
        assert!(matches!(locators[0], PlaywrightLocator::Role { .. }));
        assert!(matches!(locators[1], PlaywrightLocator::Label { .. }));
        assert!(matches!(locators[2], PlaywrightLocator::TestId { .. }));
        assert!(matches!(locators[3], PlaywrightLocator::Placeholder { .. }));
        assert!(matches!(locators[4], PlaywrightLocator::Css { .. }));

        assert_eq!(
            locators[0].to_playwright_ts(),
            "page.getByRole('textbox', { name: 'O\\'Brien\\'s \"Email\"', exact: true })"
        );
        assert_eq!(
            locators[1].to_playwright_ts(),
            "page.getByLabel('User\\'s Email', { exact: true })"
        );
        assert_eq!(
            locators[2].to_playwright_ts(),
            "page.getByTestId('email-input')"
        );
        assert_eq!(
            locators[3].to_playwright_ts(),
            "page.getByPlaceholder('you@example.com', { exact: true })"
        );
        assert_eq!(
            locators[4].to_playwright_ts(),
            "page.locator('input[name=\\'email\\']')"
        );

        assert_eq!(escape_ts_string("a\\b\nc\td"), "a\\\\b\\nc\\td");
    }

    #[test]
    fn compact_formatting_and_token_estimate() {
        let mut b = SnapshotBuilder::new("https://example.com", "Home", "frame-1");
        let link = raw_node(1, "link", "Sign in");
        b.push_node(link);

        let mut btn = raw_node(2, "button", "Submit");
        btn.state.enabled = false;
        btn.depth = 1;
        b.push_node(btn);

        let mut chk = raw_node(3, "checkbox", "Remember me");
        chk.state.checked = Some(true);
        b.push_node(chk);

        let snap = b.build();
        assert_eq!(format_node(&snap.nodes[0]), "[e1] link \"Sign in\"");
        assert_eq!(
            format_node(&snap.nodes[1]),
            "[e2] button \"Submit\" [disabled]"
        );
        assert_eq!(
            format_node(&snap.nodes[2]),
            "[e3] checkbox \"Remember me\" [checked]"
        );

        let rendered = format_snapshot(&snap);
        let expected = "URL: https://example.com\nTitle: Home\n[e1] link \"Sign in\"\n  [e2] button \"Submit\" [disabled]\n[e3] checkbox \"Remember me\" [checked]";
        assert_eq!(rendered, expected);
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert!(estimate_tokens(&rendered) > 0);
    }

    #[test]
    fn snapshot_serde_roundtrip() {
        let mut b = SnapshotBuilder::new("https://example.com", "Roundtrip", "frame-1");
        b.push_node(raw_node(1, "button", "OK"));
        let snap = b.build();

        let json = serde_json::to_string(&snap);
        assert!(json.is_ok());
        if let Ok(json_str) = json {
            let decoded: Result<SemanticSnapshot, _> = serde_json::from_str(&json_str);
            assert_eq!(decoded.ok(), Some(snap));
        }
    }

    #[test]
    fn snapshot_mode_parse_display_and_serde_roundtrip() {
        assert_eq!(SnapshotMode::default(), SnapshotMode::Visible);

        for (raw, expected) in [
            ("visible", SnapshotMode::Visible),
            ("interactive", SnapshotMode::Interactive),
            ("full", SnapshotMode::Full),
            ("INTERACTIVE", SnapshotMode::Interactive),
            ("  Full  ", SnapshotMode::Full),
        ] {
            let parsed: Result<SnapshotMode, _> = raw.parse();
            assert_eq!(parsed, Ok(expected));
        }

        let invalid: Result<SnapshotMode, _> = "bogus".parse();
        assert!(matches!(invalid, Err(DomError::InvalidSnapshotMode(_))));

        for (mode, expected_json) in [
            (SnapshotMode::Visible, "\"visible\""),
            (SnapshotMode::Interactive, "\"interactive\""),
            (SnapshotMode::Full, "\"full\""),
        ] {
            assert_eq!(mode.to_string(), mode.as_str());
            let json = serde_json::to_string(&mode);
            assert_eq!(json.as_deref().ok(), Some(expected_json));
            if let Ok(json_str) = json {
                let decoded: Result<SnapshotMode, _> = serde_json::from_str(&json_str);
                assert_eq!(decoded.ok(), Some(mode));
            }
        }
    }

    #[test]
    fn snapshot_modes_handle_offscreen_button_and_context() {
        let viewport = BoundingBox::new(0.0, 0.0, 1280.0, 720.0);
        let build_with_mode = |mode: SnapshotMode| {
            let mut b = SnapshotBuilder::new("https://example.com", "Long Page", "frame-1")
                .with_viewport(viewport)
                .with_mode(mode);

            // In-viewport interactive button
            b.push_node(raw_node(1, "button", "Top Action"));

            // Off-screen button below the fold (y > viewport height)
            let mut below_fold_btn = raw_node(2, "button", "Save Footer");
            below_fold_btn.bbox = Some(BoundingBox::new(20.0, 1400.0, 140.0, 40.0));
            b.push_node(below_fold_btn);

            // Off-screen non-interactive heading/paragraph below the fold
            let mut below_fold_heading = raw_node(3, "heading", "Footer Details");
            below_fold_heading.bbox = Some(BoundingBox::new(20.0, 1320.0, 300.0, 32.0));
            b.push_node(below_fold_heading);

            // Still invisible (display:none / aria-hidden) must be pruned in all modes
            let mut hidden_btn = raw_node(4, "button", "Hidden Footer");
            hidden_btn.bbox = Some(BoundingBox::new(20.0, 1500.0, 100.0, 40.0));
            hidden_btn.visible = false;
            b.push_node(hidden_btn);

            b.build()
        };

        let visible = build_with_mode(SnapshotMode::Visible);
        assert_eq!(
            visible
                .nodes
                .iter()
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Top Action"]
        );

        let interactive = build_with_mode(SnapshotMode::Interactive);
        assert_eq!(
            interactive
                .nodes
                .iter()
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Top Action", "Save Footer"]
        );

        let full = build_with_mode(SnapshotMode::Full);
        assert_eq!(
            full.nodes
                .iter()
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Top Action", "Save Footer", "Footer Details"]
        );
    }

    #[test]
    fn interactive_mode_preserves_clipped_scroll_container_controls() {
        let viewport = BoundingBox::new(0.0, 0.0, 1280.0, 720.0);
        let build_with_mode = |mode: SnapshotMode| {
            let mut b = SnapshotBuilder::new("https://example.com", "Scroll Panel", "frame-1")
                .with_viewport(viewport)
                .with_mode(mode);

            // Interactive button clipped inside a nested scroll container
            let mut clipped_btn = raw_node(1, "button", "Apply Filter");
            clipped_btn.clipped = true;
            b.push_node(clipped_btn);

            // Interactive combobox/select clipped inside a nested scroll container
            let mut clipped_select = raw_node(2, "combobox", "Sort Order");
            clipped_select.clipped = true;
            b.push_node(clipped_select);

            // Non-interactive paragraph clipped inside the same scroll container
            let mut clipped_text = raw_node(3, "paragraph", "Scroll to read more");
            clipped_text.clipped = true;
            b.push_node(clipped_text);

            b.build()
        };

        let visible = build_with_mode(SnapshotMode::Visible);
        assert!(visible.is_empty());

        let interactive = build_with_mode(SnapshotMode::Interactive);
        assert_eq!(
            interactive
                .nodes
                .iter()
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Apply Filter", "Sort Order"]
        );

        let full = build_with_mode(SnapshotMode::Full);
        assert_eq!(
            full.nodes
                .iter()
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Apply Filter", "Sort Order", "Scroll to read more"]
        );
    }
}
