//! bars: daily K-lines for codes via the eltdx Rust SDK.
//! Usage: bars SH600000 SZ000001 ... [--count N] [--max-pages N]
//! Prints JSON {CODE: {"bars": [{"date","open","high","low","close",
//! "volume"}]}} on stdout. Volume is in lots (same convention as the
//! Python daily jsonl files). Prices are unadjusted (AdjustMode::None),
//! same as the Python bars.get default. Default: count 800
//! (the most recent 800 bars -- enough for ~3 years of trading days).
//! NOTE: this binary uses page() (one page = latest `count` bars), NOT
//! collect(): the SDK's collect walks full history and fails when its
//! page budget runs out, so it cannot be capped to recent bars.
//! --max-pages bounds the page budget passed to the SDK.
//! Exit 0 always on the output path; "{}" when every host fails.
//! Exit 0 always on the output path; "{}" when every host fails.
#[path = "../common.rs"]
mod common;

use eltdx::types::klines::KlineQuery;
use eltdx::{BatchItemState, PageOptions, SecurityId};
use serde_json::{json, Map, Value};

fn fetch(
    client: &eltdx::TdxClient,
    ids: &[SecurityId],
    query: &KlineQuery,
) -> Result<Option<Map<String, Value>>, Box<dyn std::error::Error>> {
    let options = common::options();
    // page_many: ONE page per code (the most recent `count` bars).
    // collect_many walks the full history and FAILS when the page budget
    // runs out mid-walk, so it cannot be capped to recent bars; page()
    // is the right call for "latest N bars". If the batch errors, fall
    // back to per-code page() so one bad code cannot wipe the batch.
    let mut out: Map<String, Value> = Map::new();
    match client.klines().page_many(ids, query, &options) {
        Ok(outcome) => {
            collect_outcome(&outcome, &mut out);
        }
        Err(_) => {
            for id in ids {
                if let Ok(series) = client.klines().page(id, query, &options) {
                    collect_series(&series, &mut out);
                }
            }
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

fn collect_series(series: &eltdx::types::klines::KlineSeries, out: &mut Map<String, Value>) {
    let code = series.id().to_string().to_uppercase();
    let mut bars: Vec<Value> = Vec::new();
    for b in series.bars().items() {
        let date = match b.time().date() {
            Some(d) => d.to_string(),
            None => continue,
        };
        bars.push(json!({
            "date": date,
            "open": b.open().as_f64(),
            "high": b.high().as_f64(),
            "low": b.low().as_f64(),
            "close": b.close().as_f64(),
            "volume": common::qty_to_lots(b.volume()),
        }));
    }
    bars.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    if !bars.is_empty() {
        let mut row = Map::new();
        row.insert("bars".into(), Value::Array(bars));
        out.insert(code, Value::Object(row));
    }
}

fn collect_outcome(
    outcome: &eltdx::BatchOutcome<eltdx::types::klines::KlineSeries>,
    out: &mut Map<String, Value>,
) {
    for item in outcome.items() {
        if let BatchItemState::Present(series) = item.state() {
            collect_series(series, out);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if common::wants_help(&args) {
        println!("{}", "Usage: bars SH600000 SZ000001 ... [--count N] [--max-pages N]\n\nPrint JSON {CODE: {bars: [{date, open, high, low, close, volume}]}}.\nVolume is in lots; prices are unadjusted. Default count is 800.");
        return Ok(());
    }
    let mut count: usize = 800;
    let mut max_pages: usize = 2;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--count" => {
                count = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(800);
                i += 2;
            }
            "--max-pages" => {
                max_pages = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(1);
                i += 2;
            }
            _ => i += 1,
        }
    }
    let mut codes: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with("--") && !a.chars().all(|c| c.is_ascii_digit()))
        .map(|c| c.to_uppercase())
        .collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes.iter().filter_map(|c| c.parse().ok()).collect();
    if ids.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    let query = KlineQuery::default()
        .with_count(count)
        .and_then(|q| q.with_pages(PageOptions::new(800, max_pages, 800 * max_pages)?));
    let query = match query {
        Ok(q) => q,
        Err(e) => {
            eprintln!("bars: bad query: {e}");
            println!("{{}}");
            return Ok(());
        }
    };
    match common::try_hosts(|client| fetch(client, &ids, &query)) {
        Ok(out) => {
            println!("{}", serde_json::to_string(&Value::Object(out))?);
            Ok(())
        }
        Err(e) => {
            eprintln!("bars: all hosts failed: {e}");
            println!("{{}}");
            Ok(())
        }
    }
}
