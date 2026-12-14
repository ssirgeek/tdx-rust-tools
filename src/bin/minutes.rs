//! minutes: 1-minute bars for one trading date via the eltdx Rust SDK.
//! Usage: minutes YYYY-MM-DD SH600000 SZ000001 ...
//!   or:  minutes --batch in.jsonl out.jsonl
//!        in.jsonl lines: {"date": "YYYY-MM-DD", "codes": ["SH600000", ...]}
//!        out.jsonl lines: {"date": ..., "code": ..., "prev_close": ...,
//!        "points": [{"t","price","volume","avg"}]} (one line per code).
//!        Batch mode builds ONE client and loops over dates, so it is far
//!        cheaper than one invocation per date. Failed dates are logged to
//!        stderr and skipped.
//! Single-date mode prints JSON {CODE: {"date","prev_close","points":[...]}}.
//! Volume is in lots; "avg" is the TDX per-minute average price (VWAP
//! line) when the server provides it, else null. Exit 0 always on the
//! output path; "{}" when every host fails.
#[path = "../common.rs"]
mod common;

use eltdx::{BatchItemState, SecurityId, TradingDate};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Write};

fn fetch_one(
    client: &eltdx::TdxClient,
    ids: &[SecurityId],
    date: TradingDate,
) -> Result<Vec<(String, Map<String, Value>)>, Box<dyn std::error::Error>> {
    let options = common::options();
    let outcome = client.minutes().history_many(ids, date, &options)?;
    let mut rows = Vec::new();
    for item in outcome.items() {
        if let BatchItemState::Present(series) = item.state() {
            let code = series.id().to_string().to_uppercase();
            let mut points: Vec<Value> = Vec::new();
            for p in series.points() {
                let (h, m, _s) = match p.time().clock() {
                    Some(c) => c,
                    None => continue,
                };
                points.push(json!({
                    "t": format!("{h:02}:{m:02}"),
                    "price": p.price().as_f64(),
                    // Minute volume is decoded with QuantityUnit::Unknown
                    // and the raw wire value is already in lots (verified
                    // vs Python minutes.history); do NOT /100 it.
                    "volume": p.volume().value().as_f64(),
                    "avg": p.average().map(|a| a.as_f64()),
                }));
            }
            if !points.is_empty() {
                let mut row = Map::new();
                row.insert(
                    "date".into(),
                    json!(series
                        .trading_date()
                        .map(|d| d.to_string())
                        .unwrap_or_default()),
                );
                row.insert(
                    "prev_close".into(),
                    series
                        .previous_close()
                        .map_or(Value::Null, |v| json!(v.as_f64())),
                );
                row.insert("points".into(), Value::Array(points));
                rows.push((code, row));
            }
        }
    }
    Ok(rows)
}

fn parse_date(s: &str) -> Option<TradingDate> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    TradingDate::new(
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    )
    .ok()
}

fn run_batch(in_path: &str, out_path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::fs::File::open(in_path)?;
    let reader = BufReader::new(file);
    let mut jobs: Vec<(String, Vec<SecurityId>)> = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line)?;
        let date = v["date"].as_str().unwrap_or("").to_string();
        let codes: Vec<SecurityId> = v["codes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str())
                    .filter_map(|c| c.to_uppercase().parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        if parse_date(&date).is_some() && !codes.is_empty() {
            jobs.push((date, codes));
        }
    }
    let mut outfile = std::fs::File::create(out_path)?;
    let total = jobs.len();
    // Jobs already written. try_hosts may invoke the closure once per
    // host if an earlier host fails mid-loop; without this guard the
    // retry would duplicate the already-written jobs. Keyed by
    // (date, first code, count): one date may legitimately appear in
    // several lines (chunked code lists), so a date-only key would
    // silently skip every chunk after the first.
    let mut written: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut failed = 0usize;
    common::try_hosts(|client| {
        for (date_s, ids) in &jobs {
            let key = format!(
                "{}|{}|{}",
                date_s,
                ids.first().map(|s| s.to_string()).unwrap_or_default(),
                ids.len()
            );
            if written.contains(&key) {
                continue;
            }
            let date = parse_date(date_s).unwrap();
            match fetch_one(client, ids, date) {
                Ok(rows) => {
                    for (code, row) in rows {
                        let mut line = Map::new();
                        line.insert("date".into(), json!(date_s));
                        line.insert("code".into(), json!(code));
                        line.insert(
                            "prev_close".into(),
                            row.get("prev_close").cloned().unwrap_or(Value::Null),
                        );
                        line.insert(
                            "points".into(),
                            row.get("points").cloned().unwrap_or(Value::Null),
                        );
                        writeln!(outfile, "{}", serde_json::to_string(&Value::Object(line))?)?;
                    }
                    written.insert(key);
                }
                Err(e) => {
                    eprintln!("minutes batch: {date_s} failed: {e}");
                    failed += 1;
                }
            }
            if written.len() % 50 == 0 && !written.is_empty() {
                eprintln!(
                    "minutes batch: {}/{} dates done, {} failed",
                    written.len(),
                    total,
                    failed
                );
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(Some(()))
    })?;
    eprintln!(
        "minutes batch: done {}/{} dates, {} failed",
        written.len(),
        total,
        failed
    );
    Ok(())
}

fn fetch(
    client: &eltdx::TdxClient,
    ids: &[SecurityId],
    date: TradingDate,
) -> Result<Option<Map<String, Value>>, Box<dyn std::error::Error>> {
    let rows = fetch_one(client, ids, date)?;
    let mut out: Map<String, Value> = Map::new();
    for (code, row) in rows {
        out.insert(code, Value::Object(row));
    }
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if common::wants_help(&args) {
        println!("{}", "Usage: minutes YYYY-MM-DD SH600000 SZ000001 ...\nminutes --batch in.jsonl out.jsonl\n\nPrint intraday minute points as JSON; volume is in lots.");
        return Ok(());
    }
    if args.len() >= 3 && args[0] == "--batch" {
        return run_batch(&args[1], &args[2]);
    }
    if args.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    let date_s = &args[0];
    let date = match parse_date(date_s) {
        Some(d) => d,
        None => {
            eprintln!("minutes: date must be YYYY-MM-DD");
            println!("{{}}");
            return Ok(());
        }
    };
    let mut codes: Vec<String> = args[1..].iter().map(|c| c.to_uppercase()).collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes.iter().filter_map(|c| c.parse().ok()).collect();
    if ids.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    match common::try_hosts(|client| fetch(client, &ids, date)) {
        Ok(out) => {
            println!("{}", serde_json::to_string(&Value::Object(out))?);
            Ok(())
        }
        Err(e) => {
            eprintln!("minutes: all hosts failed: {e}");
            println!("{{}}");
            Ok(())
        }
    }
}
