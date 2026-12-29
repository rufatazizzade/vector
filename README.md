# Vector

AI-native browser runtime in Rust for agentic browsing and deterministic Playwright test compilation.

**Explore → Compile → Heal**

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `vector-cdp` | Owned async CDP WebSocket transport & flattened session multiplexer |
| `vector-browser` | Chromium lifecycle, isolated contexts, `storageState`, console/network telemetry |
| `vector-dom` | AX + DOMSnapshot fusion, pruning, stable `@eN` refs, diff engine & locator synthesis |
| `vector-action` | Auto-wait, hit-testing, stability checks, and post-action settlement |
| `vector-trace` | Append-only JSONL trace log and zero-LLM deterministic replay |
| `vector-compile` | Trace → idiomatic Playwright `.spec.ts` compiler |
| `vector-agent` | Provider-agnostic agent loop, step budget, stall detection & self-healing |
| `vector-daemon` | Persistent local daemon over Unix socket keeping Chromium warm |
| `vector-cli` | Single `vector` binary (CLI + MCP server) |
| `vector-fixtures` | Embedded `axum` torture-test server (delayed renders, overlays, shadow DOM, iframes) |

## Design & Planning

- Design System & Screens (Figma): https://www.figma.com/design/LJKpQ2WFxwKGO8G87Cg6IR
- Sprint Milestones & Issues: https://github.com/rufatazizzade/vector/milestones

## Development

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
