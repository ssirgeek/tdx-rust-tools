# Contributing

Thanks for looking. This is a small, production-used toolset, so the
bar is: keep the JSON output shapes stable, and keep every tool
exit-0-with-`{}` on total host failure (callers pipe the output and
treat empty as "no data", not as a crash).

## Development

```bash
cargo test            # unit tests (no network needed)
cargo build --release # all eight binaries
./target/release/bars --help
```

Live runs need network access to Tongdaxin quote servers on port
7709. Please do not add tests that hit those servers; unit-test the
pure conversion/parsing logic instead.

## Reporting issues

Include the exact command, the codes involved, and whether the same
code returns data in the Tongdaxin app. "No data" for a delisted or
never-traded code is expected behavior, not a bug.
