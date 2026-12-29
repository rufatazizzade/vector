# Vector

AI-native browser runtime in Rust for agentic browsing and deterministic Playwright test compilation.

**Explore → Compile → Heal**

![Vector v0.3.0 demo — Explore, Compile to zero-LLM Playwright, and Self-Heal in CI](assets/vector-demo.gif)

## Benchmarks (Linux `x86_64`, 20 iterations, deterministic local fixtures)

Measured via [`vector-bench`](https://github.com/rufatazizzade/vector-bench) on Ubuntu 24.04 with Chrome 159 (full completeness `4/4`, `5/5`, `3/3`, `4/4` on every tool):

| Tool | Transport | Cold Start (ms) | Controller RSS (MB) | Full Tree RSS (MB) |
| --- | --- | --- | --- | --- |
| **`vector` `v0.3.0`** | `cli` | **408.50** | **14.78** | 1190.23 |
| **`vector-mcp` `v0.3.0`** | `mcp-stdio` | 480.89 | **14.73** | 1186.00 |
| `agent-browser` `0.45.1` | `cli` | 773.46 | — | — |
| `playwright-mcp` | `mcp-stdio` | 355.00* | 143.60 | 1177.70 |

*\*`playwright-mcp` launches Chrome lazily on first `navigate` (`checkout.html` `open`: `540.84 ms`).*

| Page | `vector` CLI p50 | `vector-mcp` p50 | `agent-browser` p50 | `playwright-mcp` p50 | `vector` tok | `agent-browser` tok | `playwright-mcp` tok |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `checkout.html` | 5.01 ms | **3.09 ms** | 13.69 ms | 6.37 ms | **195** | 200 | 317 |
| `dashboard.html` | 15.13 ms | 13.09 ms | 15.38 ms | **10.70 ms** | **1,056** | 1,586 | 1,870 |
| `long-article.html` | 10.44 ms | 8.40 ms | 10.69 ms | **6.58 ms** | **2,435** | 2,680 | 2,781 |
| `spa-modals.html` | 4.35 ms | **2.16 ms** | 6.29 ms | 3.91 ms | **100** | 103 | 126 |

*(Token counts use `est:chars/4` when `tiktoken` is absent. Controller RSS excludes Chromium child processes; Full Tree RSS sums controller + all Chromium children.)*

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `vector-cdp` | Owned async CDP WebSocket transport & flattened session multiplexer |
| `vector-browser` | Chrome/Chromium discovery, isolated temp profiles, `storageState`, telemetry ring buffer |
| `vector-dom` | AX + DOMSnapshot fusion, pruning, stable `@eN` refs, diff engine & Playwright locator synthesis |
| `vector-action` | Auto-wait, `elementFromPoint` hit-testing, bbox stability checks & settlement diffs |
| `vector-trace` | Append-only JSONL trace format and zero-LLM replay verifier |
| `vector-compile` | Trace → idiomatic Playwright `.spec.ts` compiler with auto-URL assertions |
| `vector-agent` | Provider-agnostic agent loop (`OpenAiCompatibleProvider`), `LoopGuard`, Playwright failure log parser & locator healing |
| `vector-daemon` | Live Chromium runtime, Unix-socket daemon, CDP telemetry & embedded paper-light Web UI |
| `vector-cli` | Single `vector` binary (`daemon`, `open`, `snap`, `click`, `fill`, `trace`, `compile`, `replay`, `run`, `heal`, `ui`, `mcp`) |
| `vector-fixtures` | Embedded `axum` torture-test server (`/checkout`, `/delayed`, `/overlay`, `/shadow`, `/iframe`, `/spa`, `/auth/login`) |

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/rufatazizzade/vector/main/install.sh | bash
```

## Quick Start

```bash
# Local Web UI + visible Chrome window (http://127.0.0.1:4173)
vector ui --headful

# Daemon + CLI workflow
vector daemon start --headful
vector trace /tmp/session.jsonl
vector open https://example.com
vector snap
vector compile /tmp/session.jsonl --out /tmp/session.spec.ts

# Autonomous goal → Playwright test (OpenAI, Gemini, or local Ollama)
vector run "Submit checkout as alex@company.com" --url https://app.example.com --out checkout.spec.ts

# Self-heal broken Playwright locators from structured JSON reporter or CI logs
vector heal https://app.example.com --from-json playwright-report.json --apply
vector heal https://app.example.com --from-log playwright.log --apply

# Reuse an authenticated Playwright storageState.json session
vector heal https://app.example.com --from-json playwright-report.json --storage-state auth.json --apply

# Autonomous QA audit: crawl same-origin routes, flag objective bugs, capture error screenshots & emit regression spec
vector audit https://app.example.com --crawl --max-pages 10 --screenshot-dir ./audit-shots --emit-regression tests/regressions.spec.ts --fail-on-error

# MCP stdio server for coding agents
vector mcp
```

## MCP Setup (Claude Code / Cursor / Desktop)

```json
{
  "mcpServers": {
    "vector": {
      "command": "vector",
      "args": ["mcp"]
    }
  }
}
```

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Live headless Chrome E2E suite (8 fixtures, requires local Chrome/Chromium)
cargo test -p vector-daemon --test live_chrome -- --ignored --test-threads=2
```
