---
name: vector
description: Automate browsers, inspect semantic DOM trees, diagnose console/network bugs, compile zero-LLM Playwright tests, and self-heal broken locators using Vector MCP and CLI.
---

# Vector Browser Runtime

Use Vector for fast, low-token browser exploration and deterministic Playwright workflows (**Explore → Compile → Heal → Audit**).

## Prerequisite

Ensure the `vector` binary is installed and on `PATH`:

```bash
curl -fsSL https://raw.githubusercontent.com/rufatazizzade/vector/main/install.sh | bash
```

## MCP Workflow

- **`vector_open`** — Navigate to a URL. Returns `http_status`, `redirects`, and `headless`. Pass `headful: true` to switch to a visible browser window at runtime (or `headful: false` for headless).
- **`vector_snapshot`** — Capture a compact, DFS tree-ordered semantic snapshot with stable `@eN` refs and state flags (`required`, `disabled`, `expanded`, `type="password"`).
- **Actions** — `vector_click`, `vector_fill`, `vector_hover`, `vector_select`, `vector_press_key`, `vector_back`, `vector_reload`, `vector_wait`, `vector_viewport`.
  - Pass `snapshot: "diff"` or `snapshot: "full"` on action tools to reduce round trips. Structural diffs ignore shifted `@eN` numbers.
  - Pass `settle_ms` on `vector_click` or `vector_screenshot` when waiting for CSS reveal animations or webfonts.
- **`vector_telemetry`** — Drain console logs/errors, uncaught exceptions, and failed HTTP requests (≥400/aborted).
- **`vector_screenshot`** — Capture a PNG for visual verification.
- **`vector_compile`** — Compile a JSONL trace into a zero-LLM Playwright `.spec.ts` file (passwords are redacted to `process.env.*`).

## CLI Commands

- `vector audit <url> --crawl --screenshot-dir ./shots --record-on-failure ./frames --emit-regression tests/regressions.spec.ts --fail-on-error`
- `vector heal <url> --from-json playwright-report.json --apply`
- `vector diagnose session.jsonl --format markdown`
