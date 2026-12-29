# Vector

AI-native browser runtime in Rust for agentic browsing and deterministic Playwright test compilation.

**Explore → Compile → Heal**

## Benchmarks (Linux `x86_64`, 20 iterations, deterministic local fixtures)

Measured via [`vector-bench`](https://github.com/rufatazizzade/vector-bench) on Ubuntu 24.04 with Chrome 159 (full completeness `4/4`, `5/5`, `3/3`, `4/4` on every tool):

| Tool | Transport | Cold Start (ms) | Controller RSS (MB) | Full Tree RSS (MB) |
| --- | --- | --- | --- | --- |
| **`vector` `v0.2.0`** | `cli` | **518.6** | **14.61** | 1192.03 |
| `agent-browser` `0.45.1` | `cli` | 773.08 | — | — |
| `playwright-mcp` | `mcp-stdio` | 356.43* | 143.49 | 1180.62 |

*\*`playwright-mcp` launches Chrome lazily on first `navigate` (`checkout.html` `open`: `547.91 ms`).*

| Page | `vector` p50 (ms) | `agent-browser` p50 (ms) | `playwright-mcp` p50 (ms) | `vector` tok | `agent-browser` tok | `playwright-mcp` tok |
| --- | --- | --- | --- | --- | --- | --- |
| `checkout.html` | **5.62** | 11.79 | 6.06 | **195** | 200 | 317 |
| `dashboard.html` | 16.33 *(p95: 18.99)* | 15.37 *(p95: 23.40)* | **10.39** | **1,056** | 1,586 | 1,870 |
| `long-article.html` | 10.20 | 11.01 | **6.81** | **2,435** | 2,680 | 2,781 |
| `spa-modals.html` | 4.37 | 6.29 | **3.92** | **100** | 103 | 126 |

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

# Self-heal broken Playwright locators from a CI log
vector heal https://app.example.com --from-log playwright.log --apply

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

## Design & Planning

- Benchmarks: https://github.com/rufatazizzade/vector-bench
- Design System & Screens (Figma): https://www.figma.com/design/LJKpQ2WFxwKGO8G87Cg6IR
- Sprint Milestones & Issues: https://github.com/rufatazizzade/vector/milestones
