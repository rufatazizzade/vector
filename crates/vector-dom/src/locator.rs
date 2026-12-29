//! Ranked Playwright locator synthesis and TypeScript rendering.

use serde::{Deserialize, Serialize};

use crate::model::{SemanticNode, SemanticRole};

/// A Playwright locator strategy ordered from most semantic to fallback CSS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaywrightLocator {
    /// `page.getByRole(role, { name, exact })`
    Role {
        /// ARIA role name.
        role: String,
        /// Optional accessible name filter.
        name: Option<String>,
        /// Whether name matching should be exact.
        exact: bool,
    },
    /// `page.getByLabel(text, { exact })`
    Label {
        /// Label text.
        text: String,
        /// Whether label matching should be exact.
        exact: bool,
    },
    /// `page.getByTestId(testId)`
    TestId {
        /// Test identifier attribute value.
        test_id: String,
    },
    /// `page.getByPlaceholder(text, { exact })`
    Placeholder {
        /// Placeholder attribute text.
        text: String,
        /// Whether placeholder matching should be exact.
        exact: bool,
    },
    /// `page.getByText(text, { exact })`
    Text {
        /// Visible text content.
        text: String,
        /// Whether text matching should be exact.
        exact: bool,
    },
    /// `page.locator(selector)`
    Css {
        /// Raw CSS selector.
        selector: String,
    },
}

impl PlaywrightLocator {
    /// Returns the numeric priority rank (lower is more resilient / preferred).
    pub fn priority(&self) -> u8 {
        match self {
            Self::Role { name: Some(_), .. } => 1,
            Self::Label { .. } => 2,
            Self::TestId { .. } => 3,
            Self::Placeholder { .. } => 4,
            Self::Text { .. } => 5,
            Self::Role { name: None, .. } => 6,
            Self::Css { .. } => 7,
        }
    }

    /// Renders this locator as a Playwright TypeScript expression.
    pub fn to_playwright_ts(&self) -> String {
        match self {
            Self::Role { role, name, exact } => {
                let escaped_role = escape_ts_string(role);
                match name {
                    Some(n) => {
                        let escaped_name = escape_ts_string(n);
                        if *exact {
                            format!(
                                "page.getByRole('{escaped_role}', {{ name: '{escaped_name}', exact: true }})"
                            )
                        } else {
                            format!(
                                "page.getByRole('{escaped_role}', {{ name: '{escaped_name}' }})"
                            )
                        }
                    }
                    None => format!("page.getByRole('{escaped_role}')"),
                }
            }
            Self::Label { text, exact } => {
                let escaped = escape_ts_string(text);
                if *exact {
                    format!("page.getByLabel('{escaped}', {{ exact: true }})")
                } else {
                    format!("page.getByLabel('{escaped}')")
                }
            }
            Self::TestId { test_id } => {
                let escaped = escape_ts_string(test_id);
                format!("page.getByTestId('{escaped}')")
            }
            Self::Placeholder { text, exact } => {
                let escaped = escape_ts_string(text);
                if *exact {
                    format!("page.getByPlaceholder('{escaped}', {{ exact: true }})")
                } else {
                    format!("page.getByPlaceholder('{escaped}')")
                }
            }
            Self::Text { text, exact } => {
                let escaped = escape_ts_string(text);
                if *exact {
                    format!("page.getByText('{escaped}', {{ exact: true }})")
                } else {
                    format!("page.getByText('{escaped}')")
                }
            }
            Self::Css { selector } => {
                let escaped = escape_ts_string(selector);
                format!("page.locator('{escaped}')")
            }
        }
    }
}

/// Synthesizes candidate Playwright locators for a [`SemanticNode`], ordered best-first.
pub fn synthesize_locators(node: &SemanticNode) -> Vec<PlaywrightLocator> {
    let mut locators = Vec::new();
    let trimmed_name = node.name.trim();

    if has_semantic_role(node.role) && !trimmed_name.is_empty() {
        locators.push(PlaywrightLocator::Role {
            role: node.role.as_str().to_string(),
            name: Some(trimmed_name.to_string()),
            exact: trimmed_name.len() <= 40,
        });
    }

    if let Some(label) = node
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        locators.push(PlaywrightLocator::Label {
            text: label.to_string(),
            exact: true,
        });
    }

    let test_id = node
        .test_id
        .as_deref()
        .or_else(|| node.attributes.get("data-testid").map(String::as_str))
        .or_else(|| node.attributes.get("data-test-id").map(String::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(id) = test_id {
        locators.push(PlaywrightLocator::TestId {
            test_id: id.to_string(),
        });
    }

    if let Some(placeholder) = node
        .placeholder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        locators.push(PlaywrightLocator::Placeholder {
            text: placeholder.to_string(),
            exact: true,
        });
    }

    if !trimmed_name.is_empty() && allows_text_locator(node.role) {
        locators.push(PlaywrightLocator::Text {
            text: trimmed_name.to_string(),
            exact: true,
        });
    }

    if locators.is_empty() && has_semantic_role(node.role) {
        locators.push(PlaywrightLocator::Role {
            role: node.role.as_str().to_string(),
            name: None,
            exact: false,
        });
    }

    if let Some(selector) = node
        .css_selector
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        locators.push(PlaywrightLocator::Css {
            selector: selector.to_string(),
        });
    }

    locators.sort_by_key(PlaywrightLocator::priority);
    locators
}

/// Escapes a string for safe inclusion inside single-quoted TypeScript literals.
pub fn escape_ts_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out
}

fn has_semantic_role(role: SemanticRole) -> bool {
    !matches!(
        role,
        SemanticRole::Generic
            | SemanticRole::Text
            | SemanticRole::Presentation
            | SemanticRole::None
            | SemanticRole::Other
            | SemanticRole::Document
    )
}

fn allows_text_locator(role: SemanticRole) -> bool {
    matches!(
        role,
        SemanticRole::Text
            | SemanticRole::Paragraph
            | SemanticRole::Heading
            | SemanticRole::Alert
            | SemanticRole::Status
            | SemanticRole::ListItem
            | SemanticRole::Cell
            | SemanticRole::Link
            | SemanticRole::Button
            | SemanticRole::Tab
            | SemanticRole::MenuItem
            | SemanticRole::Option
    )
}
