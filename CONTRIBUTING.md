# Contributing to Vector

Thank you for contributing to **Vector**! Bug reports, documentation improvements, performance work, and PRs are all welcome.

## Development Setup

- **Rust** (stable toolchain with `rustfmt` and `clippy`)
- **Google Chrome or Chromium** (for live E2E tests)

Clone the repository and run the workspace checks:

```bash
git clone https://github.com/rufatazizzade/vector.git
cd vector
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### Live Chrome E2E Tests

Live browser tests are `#[ignore]` by default so CI can run unit tests quickly:

```bash
cargo test -p vector-daemon --test live_chrome -- --ignored --test-threads=2
```

### Benchmarks

Published benchmark numbers come from deterministic local fixtures in [`rufatazizzade/vector-bench`](https://github.com/rufatazizzade/vector-bench). Please do not include live third-party URLs in README or PR benchmark tables.

## Pull Request Workflow

1. Fork the repository or create a feature branch from `main`.
2. Keep changes focused and small.
3. Add or update unit tests (and E2E tests when changing browser/CDP behavior).
4. Ensure `cargo fmt`, `cargo clippy -- -D warnings`, and `cargo test --workspace` pass locally.
5. Open a pull request against `main` using the PR template.

Direct pushes to `main` are protected — all changes go through pull requests and review.

## Release Versioning

1. Bump `version` once under `[workspace.package]` in `Cargo.toml` (and run `cargo check --workspace` to update `Cargo.lock`).
2. Update release-tag examples in `action.yml`, `audit/action.yml`, `plugins/vector/.claude-plugin/plugin.json`, and `README.md` as needed.
3. Push a matching `vX.Y.Z` (or `vX.Y.Z-beta.N` prerelease) tag — `.github/workflows/release.yml` validates that the tag's base version matches `Cargo.toml` before building.

## Code of Conduct

By participating in this project, you agree to abide by the [Code of Conduct](CODE_OF_CONDUCT.md).
