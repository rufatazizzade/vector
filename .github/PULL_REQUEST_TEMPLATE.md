## Summary

<!-- Describe what this PR changes and why. -->

## Related Issues

<!-- e.g. Closes #123 -->

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] Live Chrome E2E tests pass (if browser/CDP/daemon behavior changed)
- [ ] Benchmark changes (if any) use deterministic local fixtures only (no live third-party URLs)
