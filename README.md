# tdx-rust-tools

Fast Rust command-line tools for A-share market data, built on the
[eltdx](https://github.com/electkismet/eltdx) Rust SDK (Tongdaxin protocol).
Every tool prints JSON on stdout, so the output pipes cleanly into Python,
jq, or any data pipeline.

These tools run in production every trading day behind a live A-share
monitoring site: pre-market auction screening, realtime popularity boards,
and intraday monitoring all read their data through them. They were written
because the equivalent Python calls were too slow for full-market snapshots
inside a 09:15-09:31 auction window.

## Tools

| Binary | What it does |
| --- | --- |
| `tdx-rust-tools` | 12 realtime columns per code: price, change %, amount, turnover, circulating/total market value, PE, PB, and main/super-large money flow (net and %) |
| `snap` | Realtime quote snapshot for a list of codes |
| `fullsnap` | Full-market snapshot (all ~5,500 A-shares) with open price/amount for auction analysis |
| `bars` | Daily/minute K-line bars with adjustment options |
| `minutes` | Intraday minute series |
| `ticks` | Tick-by-tick trades |
| `profiles` | Stock profile table (finance record + quote merged) |
| `push` | Streaming push bridge: subscribes to realtime updates and emits JSON lines |

## Usage

```bash
cargo build --release
./target/release/bars --help   # every binary answers --help / -h

# 12 realtime columns for two stocks
./target/release/tdx-rust-tools SH600000 SZ000001

# Full-market snapshot
./target/release/fullsnap > snapshot.json

# Daily bars
./target/release/bars SH600000 --count 60
```

Output shape (main tool):

```json
{
  "SH600000": {
    "price": 8.42,
    "change_pct": 1.93,
    "amount": 123456789.0,
    "turnover": 0.87,
    "circ_mv": 2.1e11,
    "total_mv": 2.5e11,
    "pe": 6.1,
    "pb": 0.62,
    "main_net": 1234567.0,
    "main_pct": 1.0,
    "super_net": 234567.0,
    "super_pct": 0.19
  }
}
```

Money amounts are in yuan. Turnover, change and money-flow ratios are in
percentage points.

## Design notes

- **Rust first, Python fallback.** Where the Rust SDK has the data, these
  tools are the production path; Python eltdx only fills gaps.
- **Chunked money flow.** `money_flow.daily_many` is queried in 25-code
  chunks with bounded retries, which keeps full-market runs reliable.
- **Derived fields.** The protocol has no direct turnover / market-cap /
  PE / PB fields; they are derived from the finance record (circulating
  shares, EPS, net assets per share) merged with the live quote.
- **Graceful degradation.** Codes without a finance record fall back to
  quote-only rows instead of failing the whole batch.

## Development

```bash
cargo test            # unit tests, no network needed
cargo build --release
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the output-shape rules
callers depend on, and [CHANGELOG.md](CHANGELOG.md) for release notes.

## Requirements

- Rust 1.75+ (edition 2021)
- Network access to Tongdaxin quote servers (port 7709)

## Disclaimer

For personal learning and research only. Market data comes from public
Tongdaxin servers; respect their terms and rate limits. Nothing here is
investment advice.

## License

MIT
