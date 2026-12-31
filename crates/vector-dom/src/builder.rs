//! Builder that prunes raw AX/DOM nodes into a [`SemanticSnapshot`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{
    BoundingBox, ElementRef, FrameId, NodeState, NodeTarget, SemanticNode, SemanticRole,
    SemanticSnapshot, SnapshotMode,
};

/// Raw AX/DOM node input consumed by [`SnapshotBuilder`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawNodeInput {
    /// CDP `BackendDOMNodeId`.
    pub backend_node_id: i64,
    /// Owning frame identifier.
    pub frame_id: FrameId,
    /// Optional CDP session identifier.
    pub session_id: Option<String>,
    /// Raw accessibility role string.
    pub role: String,
    /// Raw accessible name.
    pub name: String,
    /// Optional value (e.g. input value).
    pub value: Option<String>,
    /// Optional accessible description.
    pub description: Option<String>,
    /// Optional placeholder text.
    pub placeholder: Option<String>,
    /// Optional associated label.
    pub label: Option<String>,
    /// Optional explicit test id.
    pub test_id: Option<String>,
    /// Optional HTML tag name.
    pub tag_name: Option<String>,
    /// Optional hyperlink `href`.
    pub href: Option<String>,
    /// Optional HTML input `type`.
    pub input_type: Option<String>,
    /// Optional CSS selector fallback.
    pub css_selector: Option<String>,
    /// Node interaction state.
    pub state: NodeState,
    /// Bounding box in CSS pixels.
    pub bbox: Option<BoundingBox>,
    /// Whether the node is computed as visible (`display != none`, `visibility != hidden`).
    pub visible: bool,
    /// Whether the AX tree flagged the node as ignored.
    pub ignored: bool,
    /// Whether the node is clipped out of view.
    pub clipped: bool,
    /// Whether `aria-hidden="true"` applies to the node.
    pub aria_hidden: bool,
    /// Computed CSS opacity if known.
    pub opacity: Option<f64>,
    /// Tree depth.
    pub depth: usize,
    /// Raw DOM attributes.
    pub attributes: BTreeMap<String, String>,
}

impl Default for RawNodeInput {
    fn default() -> Self {
        Self {
            backend_node_id: 0,
            frame_id: String::new(),
            session_id: None,
            role: String::new(),
            name: String::new(),
            value: None,
            description: None,
            placeholder: None,
            label: None,
            test_id: None,
            tag_name: None,
            href: None,
            input_type: None,
            css_selector: None,
            state: NodeState::default(),
            bbox: None,
            visible: true,
            ignored: false,
            clipped: false,
            aria_hidden: false,
            opacity: None,
            depth: 0,
            attributes: BTreeMap::new(),
        }
    }
}

/// Configuration controlling node pruning during snapshot construction.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotBuilderConfig {
    /// Drop nodes that are invisible, `aria-hidden`, or have opacity `<= 0.0`.
    pub prune_invisible: bool,
    /// Drop nodes flagged as clipped or outside the configured viewport.
    pub prune_clipped: bool,
    /// Drop nodes whose bounding box has zero or negative width/height.
    pub prune_zero_size: bool,
    /// Drop nodes with decorative roles (`presentation`, `none`) or unlabelled images.
    pub prune_decorative: bool,
    /// Drop empty `generic`, `text`, or `group` nodes.
    pub prune_empty_generic: bool,
    /// Optional viewport bounds used for intersection clipping checks.
    pub viewport: Option<BoundingBox>,
    /// Keep non-interactive semantic nodes (headings, landmarks, text, etc.).
    pub include_non_interactive: bool,
    /// Visibility/pruning mode for off-screen and clipped element discovery.
    pub mode: SnapshotMode,
}

impl SnapshotBuilderConfig {
    /// Builds a default pruning configuration tuned for the given [`SnapshotMode`].
    pub fn for_mode(mode: SnapshotMode) -> Self {
        match mode {
            SnapshotMode::Visible => Self::default(),
            SnapshotMode::Interactive => Self {
                mode: SnapshotMode::Interactive,
                ..Self::default()
            },
            SnapshotMode::Full => Self {
                prune_clipped: false,
                include_non_interactive: true,
                mode: SnapshotMode::Full,
                ..Self::default()
            },
        }
    }
}

impl Default for SnapshotBuilderConfig {
    fn default() -> Self {
        Self {
            prune_invisible: true,
            prune_clipped: true,
            prune_zero_size: true,
            prune_decorative: true,
            prune_empty_generic: true,
            viewport: None,
            include_non_interactive: true,
            mode: SnapshotMode::default(),
        }
    }
}

/// Builds a pruned [`SemanticSnapshot`] with deterministic short element refs.
#[derive(Debug, Clone)]
pub struct SnapshotBuilder {
    url: String,
    title: String,
    frame_id: FrameId,
    generation: u64,
    config: SnapshotBuilderConfig,
    raw_nodes: Vec<RawNodeInput>,
}

impl SnapshotBuilder {
    /// Creates a new builder for a page snapshot.
    pub fn new(
        url: impl Into<String>,
        title: impl Into<String>,
        frame_id: impl Into<FrameId>,
    ) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
            frame_id: frame_id.into(),
            generation: 1,
            config: SnapshotBuilderConfig::default(),
            raw_nodes: Vec::new(),
        }
    }

    /// Sets the monotonic snapshot generation counter.
    #[must_use]
    pub fn with_generation(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }

    /// Replaces the pruning configuration.
    #[must_use]
    pub fn with_config(mut self, config: SnapshotBuilderConfig) -> Self {
        self.config = config;
        self
    }

    /// Sets the viewport bounds used for clipping checks.
    #[must_use]
    pub fn with_viewport(mut self, viewport: BoundingBox) -> Self {
        self.config.viewport = Some(viewport);
        self
    }

    /// Sets the [`SnapshotMode`] controlling off-screen and clipped node pruning.
    #[must_use]
    pub fn with_mode(mut self, mode: SnapshotMode) -> Self {
        self.config.mode = mode;
        self
    }

    /// Appends a single raw node input.
    pub fn push_node(&mut self, node: RawNodeInput) -> &mut Self {
        self.raw_nodes.push(node);
        self
    }

    /// Appends multiple raw node inputs.
    pub fn extend_nodes<I>(&mut self, nodes: I) -> &mut Self
    where
        I: IntoIterator<Item = RawNodeInput>,
    {
        self.raw_nodes.extend(nodes);
        self
    }

    /// Prunes raw nodes, assigns deterministic refs `@e1`, `@e2`, …, and returns the snapshot.
    pub fn build(self) -> SemanticSnapshot {
        let mut nodes = Vec::new();
        let mut ref_map = BTreeMap::new();
        let mut next_index: usize = 1;

        for raw in self.raw_nodes {
            let role = SemanticRole::from_ax_role(&raw.role);
            if should_prune(&raw, role, &self.config) {
                continue;
            }

            let ref_id = ElementRef::from_index(next_index);
            next_index += 1;

            let frame_id = if raw.frame_id.is_empty() {
                self.frame_id.clone()
            } else {
                raw.frame_id
            };

            let target = NodeTarget {
                backend_node_id: raw.backend_node_id,
                frame_id,
                session_id: raw.session_id,
            };

            let test_id = raw.test_id.or_else(|| {
                raw.attributes
                    .get("data-testid")
                    .or_else(|| raw.attributes.get("data-test-id"))
                    .cloned()
            });

            let label = raw
                .label
                .or_else(|| raw.attributes.get("aria-label").cloned());

            let placeholder = raw
                .placeholder
                .or_else(|| raw.attributes.get("placeholder").cloned());

            let href = raw.href.or_else(|| raw.attributes.get("href").cloned());

            let input_type = raw
                .input_type
                .or_else(|| raw.attributes.get("type").cloned());

            ref_map.insert(ref_id.clone(), target.clone());

            nodes.push(SemanticNode {
                ref_id,
                role,
                name: raw.name.trim().to_string(),
                value: raw.value,
                description: raw.description,
                placeholder,
                label,
                test_id,
                tag_name: raw.tag_name.map(|t| t.to_ascii_lowercase()),
                href,
                input_type,
                css_selector: raw.css_selector,
                state: raw.state,
                bbox: raw.bbox,
                target,
                depth: raw.depth,
                attributes: raw.attributes,
            });
        }

        // Prune redundant static text nodes already contained inside interactive/heading names.
        let container_names: Vec<String> = nodes
            .iter()
            .filter(|n| n.role != SemanticRole::Text && !n.name.is_empty())
            .map(|n| n.name.to_lowercase())
            .collect();
        let before_dedup = nodes.len();
        nodes.retain(|n| {
            if n.role != SemanticRole::Text || n.name.is_empty() {
                return true;
            }
            let lower = n.name.to_lowercase();
            !container_names.iter().any(|c| c.contains(&lower))
        });
        if nodes.len() != before_dedup {
            ref_map.clear();
            for (idx, node) in nodes.iter_mut().enumerate() {
                let ref_id = ElementRef::from_index(idx + 1);
                ref_map.insert(ref_id.clone(), node.target.clone());
                node.ref_id = ref_id;
            }
        }

        SemanticSnapshot {
            url: self.url,
            title: self.title,
            frame_id: self.frame_id,
            generation: self.generation,
            nodes,
            ref_map,
        }
    }
}

fn should_prune(raw: &RawNodeInput, role: SemanticRole, config: &SnapshotBuilderConfig) -> bool {
    if raw.ignored {
        return true;
    }

    if config.prune_invisible {
        if !raw.visible || raw.aria_hidden {
            return true;
        }
        if raw.opacity.is_some_and(|opacity| opacity <= 0.0) {
            return true;
        }
    }

    if config.prune_clipped {
        let exempt_from_clip = match config.mode {
            SnapshotMode::Visible => false,
            SnapshotMode::Interactive => role.is_interactive(),
            SnapshotMode::Full => true,
        };
        if !exempt_from_clip {
            if raw.clipped {
                return true;
            }
            if let (Some(vp), Some(bbox)) = (config.viewport, raw.bbox) {
                if !bbox.is_zero_size() && !vp.intersects(&bbox) {
                    return true;
                }
            }
        }
    }

    if config.prune_zero_size && raw.bbox.is_some_and(|bbox| bbox.is_zero_size()) {
        return true;
    }

    if config.prune_decorative {
        if role.is_decorative() {
            return true;
        }
        if role == SemanticRole::Img
            && raw.name.trim().is_empty()
            && raw.description.as_deref().unwrap_or("").trim().is_empty()
            && raw.test_id.is_none()
        {
            return true;
        }
    }

    if config.prune_empty_generic
        && matches!(
            role,
            SemanticRole::Generic | SemanticRole::Text | SemanticRole::Group
        )
        && raw.name.trim().is_empty()
        && raw.value.as_deref().unwrap_or("").trim().is_empty()
        && raw.placeholder.as_deref().unwrap_or("").trim().is_empty()
        && raw.test_id.is_none()
    {
        return true;
    }

    if config.mode != SnapshotMode::Full
        && !config.include_non_interactive
        && !role.is_interactive()
        && !role.is_heading()
        && !role.is_landmark()
    {
        return true;
    }

    false
}
