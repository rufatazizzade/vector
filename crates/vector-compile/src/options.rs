//! Configuration options for Playwright TypeScript compilation.

use serde::{Deserialize, Serialize};

/// Options controlling how a [`vector_trace::TraceDocument`] is emitted as a Playwright `.spec.ts` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileOptions {
    /// Optional explicit Playwright test title. When `None`, falls back to the trace title.
    pub test_title: Option<String>,
    /// Whether to emit explanatory comments (e.g., header metadata, step comments, heal notes).
    pub include_comments: bool,
    /// Whether to emit `expect.soft(...)` instead of hard `expect(...)` assertions.
    pub use_soft_assertions: bool,
    /// Whether to prefer `data-testid` (`page.getByTestId(...)`) over other ranked locators when available.
    pub prefer_testid: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            test_title: None,
            include_comments: true,
            use_soft_assertions: false,
            prefer_testid: false,
        }
    }
}

impl CompileOptions {
    /// Creates default compilation options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the emitted Playwright test title.
    #[must_use]
    pub fn with_test_title(mut self, title: impl Into<String>) -> Self {
        self.test_title = Some(title.into());
        self
    }

    /// Sets whether comments are emitted in the generated spec.
    #[must_use]
    pub fn with_comments(mut self, include: bool) -> Self {
        self.include_comments = include;
        self
    }

    /// Sets whether soft assertions (`expect.soft`) are emitted.
    #[must_use]
    pub fn with_soft_assertions(mut self, use_soft: bool) -> Self {
        self.use_soft_assertions = use_soft;
        self
    }

    /// Sets whether `TestId` locators are preferred when present.
    #[must_use]
    pub fn with_prefer_testid(mut self, prefer: bool) -> Self {
        self.prefer_testid = prefer;
        self
    }
}
