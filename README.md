# Vector

AI-native browser runtime in Rust for agentic browsing and deterministic Playwright test compilation.

**Explore → Compile → Heal**

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `vector-cdp` | Owned async CDP WebSocket transport & flattened session multiplexer |
| `vector-browser` | Chrome/Chromium discovery, isolated temp profiles, `storageState`, telemetry ring buffer |
| `vector-dom` | AX + DOM metadata fusion, pruning, stable `@eN` refs, diff engine & Playwright locator synthesis |
| `vector-action` | Auto-wait, `elementFromPoint` hit-testing, bbox stability checks & settlement diffs |
| `vector-trace` | Append-only JSONL trace format and zero-LLM replay verifier |
| `vector-compile` | Trace → idiomatic Playwright `.spec.ts` compiler |
| `vector-agent` | Provider-agnostic agent loop (`OpenAiCompatibleProvider` for OpenAI/Gemini/Ollama), `LoopGuard` & locator healing |
| `vector-daemon` | Live Chromium runtime, Unix-socket daemon, CDP telemetry & embedded paper-light Web UI |
| `vector-cli` | Single `vector` binary (`daemon`, `open`, `snap`, `click`, `fill`, `trace`, `compile`, `replay`, `run`, `heal`, `ui`, `mcp`) |
| `vector-fixtures` | Embedded `axum` torture-test server (`/checkout`, `/delayed`, `/overlay`, `/shadow`, `/iframe`, `/spa`, `/auth/login`) |

## Quick Start

```bash
# Local Web UI + visible Chrome window (http://127.0.0.1:4173)
cargo run -p vector-cli -- ui --headful

# Daemon + CLI workflow
cargo run -p vector-cli -- daemon start --headful
cargo run -p vector-cli -- trace /tmp/session.jsonl
cargo run -p vector-cli -- open https://example.com
cargo run -p vector-cli -- snap
cargo run -p vector-cli -- compile /tmp/session.jsonl --out /tmp/session.spec.ts

# Autonomous goal → Playwright test (OpenAI, Gemini, or local Ollama)
cargo run -p vector-cli -- run "Submit checkout as alex@company.com" --url https://app.example.com --out checkout.spec.ts

# Self-heal a broken Playwright locator against a live page
cargo run -p vector-cli -- heal https://app.example.com --role button --name "Submit Order"

# MCP stdio server for coding agents
cargo run -p vector-cli -- mcp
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

- Design System & Screens (Figma): https://www.figma.com/design/LJKpQ2WFxwKGO8G87Cg6IR
- Sprint Milestones & Issues: https://github.com/rufatazizzade/vector/milestones
