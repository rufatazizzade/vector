//! Core semantic DOM data model.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::DomError;

/// Controls how aggressively nodes are pruned for viewport visibility and clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotMode {
    /// Default compact mode: prunes clipped and off-screen nodes.
    #[default]
    Visible,
    /// Keeps interactive elements even when off-screen or clipped (e.g. scroll containers).
    Interactive,
    /// Keeps broader DOM/non-interactive context including off-screen and clipped nodes.
    Full,
}

impl SnapshotMode {
    /// Returns the lowercase string representation of this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Interactive => "interactive",
            Self::Full => "full",
        }
    }
}

impl fmt::Display for SnapshotMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SnapshotMode {
    type Err = DomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "visible" => Ok(Self::Visible),
            "interactive" => Ok(Self::Interactive),
            "full" => Ok(Self::Full),
            _ => Err(DomError::InvalidSnapshotMode(s.to_string())),
        }
    }
}

/// Identifier for a browser frame (CDP `FrameId`).
pub type FrameId = String;

/// Short deterministic element reference assigned during snapshotting (e.g. `@e1`, `@e2`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementRef(pub String);

impl ElementRef {
    /// Creates a new `ElementRef` from a string value.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Creates a canonical element reference `@e<index>` from a 1-based index.
    pub fn from_index(index: usize) -> Self {
        Self(format!("@e{index}"))
    }

    /// Returns the full reference string (e.g. `"@e1"`).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the short display id without the leading `'@'` (e.g. `"e1"`).
    pub fn short_id(&self) -> &str {
        self.0.strip_prefix('@').unwrap_or(&self.0)
    }

    /// Returns `true` if the reference matches `@e<positive integer>`.
    pub fn is_valid(&self) -> bool {
        self.0
            .strip_prefix("@e")
            .and_then(|digits| {
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    None
                } else {
                    digits.parse::<usize>().ok()
                }
            })
            .is_some_and(|n| n > 0)
    }
}

impl fmt::Display for ElementRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ElementRef {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Normalized ARIA / CDP accessibility role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticRole {
    Document,
    Heading,
    Banner,
    Navigation,
    Main,
    Region,
    ContentInfo,
    Complementary,
    Search,
    Form,
    Button,
    Link,
    Textbox,
    Searchbox,
    Checkbox,
    Radio,
    Combobox,
    Listbox,
    Option,
    Slider,
    Spinbutton,
    Switch,
    Tab,
    TabList,
    TabPanel,
    Menu,
    MenuItem,
    MenuBar,
    Dialog,
    Alert,
    AlertDialog,
    Status,
    Tooltip,
    List,
    ListItem,
    Table,
    Row,
    Cell,
    ColumnHeader,
    RowHeader,
    Grid,
    Img,
    Figure,
    Article,
    Section,
    Group,
    Paragraph,
    Text,
    Generic,
    Presentation,
    None,
    Other,
}

impl SemanticRole {
    /// Parses a raw CDP accessibility role name into a [`SemanticRole`].
    pub fn from_ax_role(role: &str) -> Self {
        match role.trim().to_ascii_lowercase().as_str() {
            "document" | "rootwebarea" | "webarea" => Self::Document,
            "heading" => Self::Heading,
            "banner" => Self::Banner,
            "navigation" => Self::Navigation,
            "main" => Self::Main,
            "region" => Self::Region,
            "contentinfo" => Self::ContentInfo,
            "complementary" => Self::Complementary,
            "search" => Self::Search,
            "form" => Self::Form,
            "button" => Self::Button,
            "link" => Self::Link,
            "textbox" | "text" | "textfield" => Self::Textbox,
            "searchbox" => Self::Searchbox,
            "checkbox" => Self::Checkbox,
            "radio" => Self::Radio,
            "combobox" => Self::Combobox,
            "listbox" => Self::Listbox,
            "option" | "listboxoption" => Self::Option,
            "slider" => Self::Slider,
            "spinbutton" => Self::Spinbutton,
            "switch" => Self::Switch,
            "tab" => Self::Tab,
            "tablist" => Self::TabList,
            "tabpanel" => Self::TabPanel,
            "menu" => Self::Menu,
            "menuitem" | "menuitemcheckbox" | "menuitemradio" => Self::MenuItem,
            "menubar" => Self::MenuBar,
            "dialog" => Self::Dialog,
            "alert" => Self::Alert,
            "alertdialog" => Self::AlertDialog,
            "status" => Self::Status,
            "tooltip" => Self::Tooltip,
            "list" => Self::List,
            "listitem" => Self::ListItem,
            "table" => Self::Table,
            "row" => Self::Row,
            "cell" | "gridcell" => Self::Cell,
            "columnheader" => Self::ColumnHeader,
            "rowheader" => Self::RowHeader,
            "grid" => Self::Grid,
            "img" | "image" => Self::Img,
            "figure" => Self::Figure,
            "article" => Self::Article,
            "section" => Self::Section,
            "group" => Self::Group,
            "paragraph" => Self::Paragraph,
            "statictext" | "inlinetextbox" => Self::Text,
            "generic" | "genericcontainer" => Self::Generic,
            "presentation" => Self::Presentation,
            "none" | "ignored" => Self::None,
            _ => Self::Other,
        }
    }

    /// Returns the lowercase ARIA role string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Heading => "heading",
            Self::Banner => "banner",
            Self::Navigation => "navigation",
            Self::Main => "main",
            Self::Region => "region",
            Self::ContentInfo => "contentinfo",
            Self::Complementary => "complementary",
            Self::Search => "search",
            Self::Form => "form",
            Self::Button => "button",
            Self::Link => "link",
            Self::Textbox => "textbox",
            Self::Searchbox => "searchbox",
            Self::Checkbox => "checkbox",
            Self::Radio => "radio",
            Self::Combobox => "combobox",
            Self::Listbox => "listbox",
            Self::Option => "option",
            Self::Slider => "slider",
            Self::Spinbutton => "spinbutton",
            Self::Switch => "switch",
            Self::Tab => "tab",
            Self::TabList => "tablist",
            Self::TabPanel => "tabpanel",
            Self::Menu => "menu",
            Self::MenuItem => "menuitem",
            Self::MenuBar => "menubar",
            Self::Dialog => "dialog",
            Self::Alert => "alert",
            Self::AlertDialog => "alertdialog",
            Self::Status => "status",
            Self::Tooltip => "tooltip",
            Self::List => "list",
            Self::ListItem => "listitem",
            Self::Table => "table",
            Self::Row => "row",
            Self::Cell => "cell",
            Self::ColumnHeader => "columnheader",
            Self::RowHeader => "rowheader",
            Self::Grid => "grid",
            Self::Img => "img",
            Self::Figure => "figure",
            Self::Article => "article",
            Self::Section => "section",
            Self::Group => "group",
            Self::Paragraph => "paragraph",
            Self::Text => "text",
            Self::Generic => "generic",
            Self::Presentation => "presentation",
            Self::None => "none",
            Self::Other => "other",
        }
    }

    /// Returns `true` if the role represents a user-interactive control.
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Link
                | Self::Textbox
                | Self::Searchbox
                | Self::Checkbox
                | Self::Radio
                | Self::Combobox
                | Self::Listbox
                | Self::Option
                | Self::Slider
                | Self::Spinbutton
                | Self::Switch
                | Self::Tab
                | Self::MenuItem
        )
    }

    /// Returns `true` if the role is a page landmark.
    pub fn is_landmark(self) -> bool {
        matches!(
            self,
            Self::Banner
                | Self::Navigation
                | Self::Main
                | Self::Region
                | Self::ContentInfo
                | Self::Complementary
                | Self::Search
                | Self::Form
        )
    }

    /// Returns `true` if the role explicitly marks content as decorative or hidden.
    pub fn is_decorative(self) -> bool {
        matches!(self, Self::Presentation | Self::None)
    }

    /// Returns `true` if the role is a heading.
    pub fn is_heading(self) -> bool {
        matches!(self, Self::Heading)
    }
}

impl fmt::Display for SemanticRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Axis-aligned bounding box in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    /// Left coordinate in pixels.
    pub x: f64,
    /// Top coordinate in pixels.
    pub y: f64,
    /// Width in pixels.
    pub width: f64,
    /// Height in pixels.
    pub height: f64,
}

impl BoundingBox {
    /// Creates a new bounding box.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` if either dimension is zero or negative.
    pub fn is_zero_size(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns the center point `(cx, cy)` of the box.
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Returns `true` if this bounding box overlaps with `other`.
    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.x + other.width
            && self.x + self.width > other.x
            && self.y < other.y + other.height
            && self.y + self.height > other.y
    }

    /// Returns `true` if the point `(px, py)` lies within the box (inclusive).
    pub fn contains_point(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Interactive and ARIA state flags for a [`SemanticNode`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeState {
    /// Whether the element is enabled (not disabled).
    pub enabled: bool,
    /// Whether the element currently has keyboard focus.
    pub focused: bool,
    /// Checked state for checkboxes, radios, and switches.
    pub checked: Option<bool>,
    /// Selected state for options and tabs.
    pub selected: Option<bool>,
    /// Expanded state for disclosures, comboboxes, and accordions.
    pub expanded: Option<bool>,
    /// Whether the form control is required.
    pub required: bool,
    /// Whether the form control is read-only.
    pub readonly: bool,
    /// Whether the control currently fails validation.
    pub invalid: bool,
    /// Heading level (1–6) when `role == SemanticRole::Heading`.
    pub level: Option<u8>,
}

impl Default for NodeState {
    fn default() -> Self {
        Self {
            enabled: true,
            focused: false,
            checked: None,
            selected: None,
            expanded: None,
            required: false,
            readonly: false,
            invalid: false,
            level: None,
        }
    }
}

/// CDP addressing information mapped to an [`ElementRef`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeTarget {
    /// CDP `BackendDOMNodeId`.
    pub backend_node_id: i64,
    /// Owning frame identifier.
    pub frame_id: FrameId,
    /// Optional CDP session identifier for out-of-process iframes.
    pub session_id: Option<String>,
}

/// A pruned, semantically normalized node in a [`SemanticSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticNode {
    /// Short deterministic ref (e.g. `@e1`).
    pub ref_id: ElementRef,
    /// Normalized accessibility role.
    pub role: SemanticRole,
    /// Accessible name (trimmed).
    pub name: String,
    /// Current value (e.g. input text).
    pub value: Option<String>,
    /// Accessible description.
    pub description: Option<String>,
    /// Input placeholder text.
    pub placeholder: Option<String>,
    /// Associated `<label>` or `aria-label`.
    pub label: Option<String>,
    /// Explicit test id (`data-testid` / `data-test-id`).
    pub test_id: Option<String>,
    /// Lowercase HTML tag name if known.
    pub tag_name: Option<String>,
    /// Hyperlink target (`href`) if applicable.
    pub href: Option<String>,
    /// HTML input `type` attribute if applicable.
    pub input_type: Option<String>,
    /// Fallback CSS selector for targeting.
    pub css_selector: Option<String>,
    /// Current interaction/ARIA state.
    pub state: NodeState,
    /// Bounding box in CSS pixels if known.
    pub bbox: Option<BoundingBox>,
    /// Underlying CDP target addressing info.
    pub target: NodeTarget,
    /// Tree indentation depth.
    pub depth: usize,
    /// Additional sorted attributes captured from the DOM.
    pub attributes: BTreeMap<String, String>,
}

/// Point-in-time semantic representation of a page or frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticSnapshot {
    /// Current page URL.
    pub url: String,
    /// Current page title.
    pub title: String,
    /// Top-level frame identifier.
    pub frame_id: FrameId,
    /// Monotonic snapshot generation counter.
    pub generation: u64,
    /// Ordered list of retained semantic nodes.
    pub nodes: Vec<SemanticNode>,
    /// Lookup map from short ref to underlying CDP target.
    pub ref_map: BTreeMap<ElementRef, NodeTarget>,
}

impl SemanticSnapshot {
    /// Looks up a node by its [`ElementRef`].
    pub fn get_node(&self, ref_id: &ElementRef) -> Option<&SemanticNode> {
        self.nodes.iter().find(|n| &n.ref_id == ref_id)
    }

    /// Resolves an [`ElementRef`] to its underlying [`NodeTarget`].
    pub fn resolve_ref(&self, ref_id: &ElementRef) -> Option<&NodeTarget> {
        self.ref_map.get(ref_id)
    }

    /// Iterates over interactive nodes in document order.
    pub fn interactive_nodes(&self) -> impl Iterator<Item = &SemanticNode> {
        self.nodes.iter().filter(|n| n.role.is_interactive())
    }

    /// Returns the total number of retained nodes.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the snapshot contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}
