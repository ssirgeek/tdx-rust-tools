# Changelog

## Unreleased

- Every binary now answers `--help` / `-h` with usage text and exits
  before any network access (previously `--help` was treated as a
  stock code).
- Unit tests for the shared unit-conversion helpers (fraction vs
  percentage points, lots vs shares) and the help-flag check.
- CI now runs `cargo test` in addition to the release build.
- Corrected the `bars` header comment, which advertised a `--full`
  flag that was never implemented.

## 0.1.0 — 2026-12-14

- First public release: eight JSON-emitting command-line tools
  (`tdx-rust-tools`, `snap`, `fullsnap`, `bars`, `minutes`, `ticks`,
  `profiles`, `push`) built on the eltdx Rust SDK.
