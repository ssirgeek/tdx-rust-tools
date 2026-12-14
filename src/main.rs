//! eltdx-market: fetch the 12 realtime market columns for codes via the
//! eltdx Rust SDK and print JSON {CODE: {col: value}} on stdout.
//! Drop-in replacement for tdx-rank-db/eltdx_quotes_json.py (same output
//! shape, same semantics): price/change_pct/amount/turnover/circ_mv/
//! total_mv/pe/pb from stock_profile_table (+ quote-only fallback for
//! codes without a finance record), main_net/main_pct/super_net/
//! super_pct from money_flow.daily_many. Money amounts are yuan.
//! Usage: eltdx-rust-market SH600000 SZ000001 ...
use eltdx::{
    BatchItemState, FinanceField, FinanceValue, OperationOptions, ProfileQuery,
    QuantityUnit, RatioUnit, SecurityId, TdxClient,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

// Known-good 7709 hosts (from the Python eltdx default list), tried in order.
const HOSTS: &[&str] = &[
    "116.205.183.150:7709",
    "116.205.171.132:7709",
    "111.230.186.52:7709",
];

fn ratio_to_pct(r: eltdx::Ratio) -> f64 {
    // Ratio::value().as_f64() is in the ratio's own unit. The wire
    // change_pct is a Fraction; main_ratio may be either. Normalize to
    // percentage points (what the Python helper emits).
    match r.unit() {
        RatioUnit::Fraction => r.value().as_f64() * 100.0,
        _ => r.value().as_f64(),
    }
}

fn qty_to_shares(q: eltdx::Quantity) -> f64 {
    // Volume arrives in Lots (1 lot = 100 shares); finance share counts
    // are already in Shares.
    match q.unit() {
        QuantityUnit::Lots => q.value().as_f64() * 100.0,
        _ => q.value().as_f64(),
    }
}

fn fin_f64(fin: &eltdx::FinanceRecord, field: FinanceField) -> Option<f64> {
    match fin.value(field)? {
        FinanceValue::PerShare(p) => Some(p.as_f64()),
        FinanceValue::Shares(q) => Some(qty_to_shares(q)),
        FinanceValue::Money(a) => Some(a.value().as_f64()),
        FinanceValue::Count(v) => Some(v),
        FinanceValue::Unclassified { value, .. } => Some(value as f64),
        _ => None,
    }
}

fn row_from_profile(p: &eltdx::StockProfile) -> Option<(String, Map<String, Value>)> {
    let last = p.last()?.as_f64();
    if last == 0.0 {
        return None;
    }
    let code = p.id().to_string().to_uppercase();
    let change_pct = p.change_pct().map(ratio_to_pct);
    let amount = p.amount().map(|a| a.value().as_f64());
    // Shares / EPS / BPS come from the finance record (None when the
    // code has no finance record, which makes this a quote-only row).
    let fin = p.finance();
    let eps = fin.and_then(|f| fin_f64(f, FinanceField::Eps));
    let bps = fin.and_then(|f| fin_f64(f, FinanceField::NetAssetsPerShare));
    let circ_shares = fin.and_then(|f| fin_f64(f, FinanceField::CirculatingShares));
    let total_shares = fin.and_then(|f| fin_f64(f, FinanceField::TotalShares));
    let circ_mv = circ_shares.map(|s| last * s);
    let total_mv = total_shares.map(|s| last * s);
    // Turnover (%) = volume(shares) / circulating shares * 100.
    let turnover = match (p.volume(), circ_shares) {
        (Some(v), Some(cs)) if cs != 0.0 => Some(qty_to_shares(v) / cs * 100.0),
        _ => None,
    };
    let pe = match eps {
        Some(e) if e != 0.0 => Some(last / e),
        _ => None,
    };
    let pb = match bps {
        Some(b) if b != 0.0 => Some(last / b),
        _ => None,
    };
    let mut row = Map::new();
    row.insert("price".into(), json!(last));
    row.insert(
        "change_pct".into(),
        change_pct.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "amount".into(),
        amount.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "turnover".into(),
        turnover.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "circ_mv".into(),
        circ_mv.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "total_mv".into(),
        total_mv.map_or(Value::Null, |v| json!(v)),
    );
    row.insert("pe".into(), pe.map_or(Value::Null, |v| json!(v)));
    row.insert("pb".into(), pb.map_or(Value::Null, |v| json!(v)));
    row.insert("main_net".into(), Value::Null);
    row.insert("main_pct".into(), Value::Null);
    row.insert("super_net".into(), Value::Null);
    row.insert("super_pct".into(), Value::Null);
    Some((code, row))
}

fn row_from_snapshot(s: &eltdx::Snapshot) -> Option<(String, Map<String, Value>)> {
    let last = s.last().as_f64();
    if last == 0.0 {
        return None;
    }
    // Python fallback requires last_price and pre_close_price.
    let pre = s.pre_close().as_f64();
    if pre == 0.0 {
        return None;
    }
    let code = s.id().to_string().to_uppercase();
    let change_pct = s.change_pct().map(ratio_to_pct);
    let amount = Some(s.amount().value().as_f64());
    let mut row = Map::new();
    row.insert("price".into(), json!(last));
    row.insert(
        "change_pct".into(),
        change_pct.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "amount".into(),
        amount.map_or(Value::Null, |v| json!(v)),
    );
    row.insert("turnover".into(), Value::Null);
    row.insert("circ_mv".into(), Value::Null);
    row.insert("total_mv".into(), Value::Null);
    row.insert("pe".into(), Value::Null);
    row.insert("pb".into(), Value::Null);
    row.insert("main_net".into(), Value::Null);
    row.insert("main_pct".into(), Value::Null);
    row.insert("super_net".into(), Value::Null);
    row.insert("super_pct".into(), Value::Null);
    Some((code, row))
}

fn err_security(e: &eltdx::Error) -> Option<String> {
    // Walk the error and its sources looking for the ("security", CODE)
    // context that require_precision attaches when a code has no price
    // precision (i.e. no data at all, e.g. SH920309). Mirrors the Python
    // helper's MissingCodesError retry.
    let mut cur: Option<&(dyn std::error::Error + 'static)> =
        Some(e as &(dyn std::error::Error + 'static));
    while let Some(err) = cur {
        if let Some(el) = err.downcast_ref::<eltdx::Error>() {
            for (k, v) in el.context() {
                if k == "security" {
                    return Some(v.clone());
                }
            }
        }
        cur = err.source();
    }
    None
}

fn finish_with_flow(
    client: &TdxClient,
    options: &OperationOptions,
    mut out: Map<String, Value>,
) -> eltdx::Result<Map<String, Value>> {
    // money_flow.daily_many for the codes we have rows for, in chunks of
    // 25. A single daily_many over ~150 codes intermittently fails as a
    // whole (timeout/server error) and the old `if let Ok(...)` then
    // silently dropped money flow for EVERY code (2026-11-19: 14:58
    // snapshot main_net 0/150 while 100-code batches worked). Chunking
    // isolates a failure to its chunk; a failed chunk is logged to
    // stderr and the other chunks still merge.
    let have: Vec<SecurityId> = out
        .keys()
        .filter_map(|c| c.parse().ok())
        .collect();
    let mut flow_map: HashMap<String, (f64, f64, f64, f64)> = HashMap::new();
    for chunk in have.chunks(25) {
        match client.money_flow().daily_many(chunk, options) {
            Ok(flow) => {
                for item in flow.items() {
                    if let BatchItemState::Present(daily) = item.state() {
                        if let Some(rec) = daily.records().first() {
                            let total = rec.total_amount().value().as_f64();
                            let main_net = rec.main_net().value().as_f64();
                            let main_pct = ratio_to_pct(rec.main_ratio());
                            // Size buckets: [super_large, large, medium, small].
                            let super_net = rec.main_size_net()[0].value().as_f64();
                            let super_pct = if total != 0.0 {
                                super_net / total * 100.0
                            } else {
                                0.0
                            };
                            flow_map.insert(
                                daily.id().to_string().to_uppercase(),
                                (main_net, main_pct, super_net, super_pct),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "money_flow chunk ({} codes) failed: {e}",
                    chunk.len()
                );
            }
        }
    }
    for (code, (mnet, mpct, snet, spct)) in flow_map {
        if let Some(Value::Object(row)) = out.get_mut(&code) {
            row.insert("main_net".into(), json!(mnet));
            row.insert("main_pct".into(), json!(mpct));
            row.insert("super_net".into(), json!(snet));
            row.insert("super_pct".into(), json!(spct));
        }
    }
    Ok(out)
}

fn fetch_for_host(
    endpoint: std::net::SocketAddr,
    ids: &[SecurityId],
) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    let client = TdxClient::builder()
        .endpoints(vec![endpoint])
        .pool_size(1)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(30))
        .build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(30));
    let result = (|| -> eltdx::Result<Map<String, Value>> {
        let mut out: Map<String, Value> = Map::new();
        // 1. stock_profile_table, retrying without codes that lack price
        // precision (no data at all). Rows carry finance: None for codes
        // without a finance record (quote-only fields, nulls for the
        // finance-derived ones), so no MissingCodesError retry is needed.
        let mut remaining: Vec<SecurityId> = ids.to_vec();
        let mut dropped: Vec<SecurityId> = Vec::new();
        let mut table = None;
        for _ in 0..5 {
            if remaining.is_empty() {
                break;
            }
            match client.helpers().stock_profile_table(
                &remaining,
                &ProfileQuery::default(),
                &options,
            ) {
                Ok(t) => {
                    table = Some(t);
                    break;
                }
                Err(e) => {
                    if let Some(code) = err_security(&e) {
                        if let Ok(bad) = code.parse::<SecurityId>() {
                            dropped.push(bad.clone());
                            remaining.retain(|id| *id != bad);
                            continue;
                        }
                    }
                    return Err(e.into());
                }
            }
        }
        let table = match table {
            Some(t) => t,
            None => {
                // All codes dropped or table never succeeded: fall through
                // to the snapshot fallback for everything.
                dropped = ids.to_vec();
                remaining = Vec::new();
                // Build an empty table stand-in by skipping to fallback.
                // (We return early via the missing-code path below.)
                let mut out: Map<String, Value> = Map::new();
                if let Ok(snaps) = client.quotes().snapshots(&dropped, &options) {
                    for item in snaps.items() {
                        if let BatchItemState::Present(snap) = item.state() {
                            if let Some((code, row)) = row_from_snapshot(snap) {
                                out.insert(code, Value::Object(row));
                            }
                        }
                    }
                }
                return finish_with_flow(&client, &options, out);
            }
        };
        for profile in table.rows() {
            if let Some((code, row)) = row_from_profile(profile) {
                out.insert(code, Value::Object(row));
            }
        }
        // 2. Quote-only fallback for codes absent from the table entirely
        // (dropped for no precision, or simply not returned).
        let have: HashSet<String> = out.keys().cloned().collect();
        let mut missing: Vec<SecurityId> = dropped;
        missing.extend(
            ids.iter()
                .filter(|id| !have.contains(&id.to_string().to_uppercase()))
                .cloned(),
        );
        missing.sort_by(|a, b| a.to_string().cmp(&b.to_string()));
        missing.dedup();
        if !missing.is_empty() {
            if let Ok(snaps) = client.quotes().snapshots(&missing, &options) {
                for item in snaps.items() {
                    if let BatchItemState::Present(snap) = item.state() {
                        if let Some((code, row)) = row_from_snapshot(snap) {
                            out.insert(code, Value::Object(row));
                        }
                    }
                }
            }
        }
        if out.is_empty() {
            return Ok(out);
        }
        return finish_with_flow(&client, &options, out);
    })();
    let cleanup = client.close();
    match (result, cleanup) {
        (Err(e), Err(c)) => {
            eprintln!("close also failed: {c}");
            Err(e.into())
        }
        (Err(e), _) => Err(e.into()),
        (Ok(out), Err(c)) => Err(c.into()),
        (Ok(out), Ok(())) => Ok(out),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", "Usage: tdx-rust-tools SH600000 SZ000001 ...\n\nPrint 12 realtime columns per code as JSON: price, change %, amount,\nturnover, circulating/total market value, PE, PB, and main/super-large\nmoney flow. Money amounts are in yuan; ratios are percentage points.");
        return Ok(());
    }
    if args.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    let mut codes: Vec<String> = args.iter().map(|c| c.to_uppercase()).collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes
        .iter()
        .filter_map(|c| c.parse().ok())
        .collect();
    if ids.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    let mut last_err: Option<Box<dyn std::error::Error>> = None;
    for host in HOSTS {
        let endpoint: std::net::SocketAddr = match host.parse() {
            Ok(e) => e,
            Err(_) => continue,
        };
        match fetch_for_host(endpoint, &ids) {
            Ok(out) if !out.is_empty() => {
                println!("{}", serde_json::to_string(&Value::Object(out))?);
                return Ok(());
            }
            Ok(_) => continue,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        }
    }
    if let Some(e) = last_err {
        eprintln!("eltdx-market: all hosts failed: {e}");
    }
    println!("{{}}");
    Ok(())
}
