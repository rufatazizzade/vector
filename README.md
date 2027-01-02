# Vector

AI-native browser runtime in Rust for agentic browsing and deterministic Playwright test compilation.

**Explore → Compile → Heal**

![Vector v0.6.0 demo — Explore, Compile, Heal, Audit & Diagnose](assets/vector-demo.gif)

## Benchmarks (Linux `x86_64`, 100 iterations, public corpus)

Measured via [`vector-bench`](https://github.com/rufatazizzade/vector-bench) on Ubuntu 24.04 across 6 public sites (100 iterations per page):

| Tool | Transport | Cold Start (ms) | Controller RSS (MB) | Full Tree RSS (MB) |
| --- | --- | --- | --- | --- |
| **`vector` `v0.6.0`** | `cli` | **469.36** | **64.66** | 1499.58 |
| **`vector-mcp` `v0.6.0`** | `mcp-stdio` | **432.77** | **92.38** | 1517.68 |
| `agent-browser` | `cli` | 1519.73 | — | — |
| `playwright-mcp` | `mcp-stdio` | 341.28* | 223.30 | 1502.87 |

*\*`playwright-mcp` launches Chrome lazily on first `navigate`.*

| Page | `vector-mcp` p50 | `agent-browser` p50 | `playwright-mcp` p50 | `vector` tok | `agent-browser` tok | `playwright-mcp` tok |
| --- | --- | --- | --- | --- | --- | --- |
| `news.ycombinator.com` | 39.38 ms | 54.57 ms | **33.54 ms** | **6,179** | 6,977 | 10,833 |
| Wikipedia (`Rust`) | 767.73 ms | 806.11 ms | **303.04 ms** | **73,910** | 104,182 | 126,556 |
| `playwright.dev` | 13.89 ms | 19.33 ms | **10.76 ms** | **2,342** | 2,362 | 3,554 |
| `rust-lang.org` | 13.45 ms | 19.96 ms | **9.29 ms** | 2,146 | **1,989** | 2,900 |
| TodoMVC | **2.81 ms** | 6.90 ms | 3.59 ms | 162 | **116** | 216 |
| `the-internet` | 21.17 ms | 24.15 ms | **10.00 ms** | **3,059** | 4,428 | 5,150 |

*(Controller RSS excludes Chromium child processes; Full Tree RSS sums controller + all Chromium children. `vector` uses 25–43% fewer tokens than `playwright-mcp` on all 6 sites.)*

## Browser Compatibility Matrix

| Engine | Binary Discovery | Full Automation (CDP) | Platform CI |
| --- | --- | --- | --- |
| **Chromium** (Chrome, Chromium, Edge, Brave) | System + per-user paths + `PATH` | **Yes** | Linux, macOS, Windows |
| **Firefox** (Gecko) | System + per-user paths + `PATH` | Discovery-only | Planned |
| **WebKit** (Safari, MiniBrowser) | System + per-user paths + `PATH` | Discovery-only | Planned |

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `vector-cdp` | Owned async CDP WebSocket transport & flattened session multiplexer |
| `vector-browser` | Cross-browser discovery (Chromium, Firefox, WebKit + per-user paths), isolated temp profiles, `storageState`, telemetry ring buffer |
| `vector-dom` | AX + DOMSnapshot fusion, pruning, stable `@eN` refs, diff engine & Playwright locator synthesis |
| `vector-action` | Auto-wait, `elementFromPoint` hit-testing, bbox stability checks & settlement diffs |
| `vector-trace` | Append-only JSONL trace format and zero-LLM replay verifier |
| `vector-compile` | Trace → idiomatic Playwright `.spec.ts` compiler with auto-URL assertions |
| `vector-agent` | Provider-agnostic agent loop (`OpenAiCompatibleProvider`), `LoopGuard`, Playwright failure log parser & locator healing |
| `vector-daemon` | Live Chromium runtime, Unix-socket & Windows TCP loopback daemon, CDP screencast ring buffer, telemetry & embedded paper-light Web UI |
| `vector-cli` | Single `vector` binary (`daemon`, `open`, `snap`, `click`, `fill`, `trace`, `compile`, `replay`, `diagnose`, `run`, `heal`, `audit`, `ui`, `mcp`) |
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

# Autonomous QA audit: crawl same-origin routes, flag objective bugs, capture error screenshots & screencast frames on failure
vector audit https://app.example.com --crawl --max-pages 10 --screenshot-dir ./audit-shots --record-on-failure ./audit-frames --emit-regression tests/regressions.spec.ts --fail-on-error

# Diagnose likely flake root cause from a recorded JSONL trace
vector diagnose /tmp/session.jsonl --format markdown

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

Or install as a **Claude Code plugin**:

```bash
claude plugin marketplace add rufatazizzade/vector
claude plugin install vector@vector-marketplace
```

## Privacy & Update Checks

When running interactively in a terminal, `vector` checks at most once every 24 hours for a newer stable release via `vector-updates.rufatazizzade.workers.dev/latest` (with automatic fallback to GitHub Releases). The check sends only:

- CLI version, OS, CPU architecture, install channel (`homebrew` or `binary`), and a random anonymous install UUID stored in `$XDG_CACHE_HOME/vector/update-check.json`.
- **Never sent:** URLs, DOM snapshots, selectors, traces, commands, credentials, or PII.
- Automatically skipped for `vector mcp`, `--format json`, and non-TTY pipes.
- Opt out anytime: set `DO_NOT_TRACK=1` or `VECTOR_NO_TELEMETRY=1` (direct GitHub check without anonymous ping), or `VECTOR_NO_UPDATE_CHECK=1` (disable update checks completely).

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Live headless Chrome E2E suite (8 fixtures, requires local Chrome/Chromium)
cargo test -p vector-daemon --test live_chrome -- --ignored --test-threads=2
```
