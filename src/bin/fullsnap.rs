//! eltdx-rust-fullsnap: fetch full quote snapshots for codes via the
//! eltdx Rust SDK and print JSON {CODE: {field: value}} on stdout.
//! Covers the snapshot fields the VPS Python pipelines read:
//! last, pre_close, open, high, low, volume (lots), amount (yuan),
//! change_pct (percentage points), open_amount_yuan, open_volume_lots
//! (open_amount/open_price/100). Money in yuan, volume in lots.
//! Usage: eltdx-rust-fullsnap SH600000 SZ000001 ...
use eltdx::{BatchItemState, MissingPolicy, OperationOptions, SecurityId, TdxClient};
use serde_json::{json, Map, Value};
use std::time::Duration;

// Known-good 7709 hosts (from the Python eltdx default list), tried in order.
const HOSTS: [&str; 3] = [
    "116.205.183.150:7709",
    "116.205.171.132:7709",
    "111.230.186.52:7709",
];

fn err_security(e: &eltdx::Error) -> Option<String> {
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

fn row_from_snapshot(s: &eltdx::Snapshot) -> Option<(String, Map<String, Value>)> {
    let last = s.last().as_f64();
    let pre = s.pre_close().as_f64();
    let open = s.open().as_f64();
    let high = s.high().as_f64();
    let low = s.low().as_f64();
    let vol_lots = s.total().value().as_f64();
    let amount = s.amount().value().as_f64();
    let change_pct = s.change_pct().map(|r| match r.unit() {
        eltdx::RatioUnit::Fraction => r.value().as_f64() * 100.0,
        _ => r.value().as_f64(),
    });
    // open_amount: the wire raw value is in units of 100 yuan (verified:
    // raw 151662 == Python open_amount_yuan 15166200 for SH600000).
    let open_amount = s.open_amount_raw().map(|v| v as f64 * 100.0);
    let open_vol_lots = match (open_amount, open) {
        (Some(a), o) if o != 0.0 => Some(a / o / 100.0),
        _ => None,
    };
    let code = s.id().to_string().to_uppercase();
    let mut row = Map::new();
    row.insert("last".into(), json!(last));
    row.insert("pre_close".into(), json!(pre));
    row.insert("open".into(), json!(open));
    row.insert("high".into(), json!(high));
    row.insert("low".into(), json!(low));
    row.insert("volume_lots".into(), json!(vol_lots));
    row.insert("amount".into(), json!(amount));
    row.insert(
        "change_pct".into(),
        change_pct.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "open_amount".into(),
        open_amount.map_or(Value::Null, |v| json!(v)),
    );
    row.insert(
        "open_volume_lots".into(),
        open_vol_lots.map_or(Value::Null, |v| json!(v)),
    );
    Some((code, row))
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
        let mut remaining: Vec<SecurityId> = ids.to_vec();
        for _ in 0..5 {
            if remaining.is_empty() {
                break;
            }
            let mut ok = true;
            for chunk in remaining.chunks(500) {
                match client
                    .quotes()
                    .snapshots_with_policy(chunk, MissingPolicy::AllowPartial, &options)
                {
                    Ok(snaps) => {
                        for item in snaps.items() {
                            if let BatchItemState::Present(s) = item.state() {
                                if let Some((code, row)) = row_from_snapshot(s) {
                                    out.insert(code, Value::Object(row));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Some(code) = err_security(&e) {
                            if let Ok(bad) = code.parse::<SecurityId>() {
                                remaining.retain(|id| *id != bad);
                                ok = false;
                                break;
                            }
                        }
                        return Err(e);
                    }
                }
            }
            if ok {
                break;
            }
        }
        Ok(out)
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
        println!("{}", "Usage: fullsnap SH600000 SZ000001 ...\n\nPrint full quote snapshots as JSON {CODE: {field: value}}: last,\npre_close, open, high, low, volume_lots, amount, change_pct,\nopen_amount (yuan), open_volume_lots.");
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
        eprintln!("eltdx-rust-fullsnap: all hosts failed: {e}");
    }
    println!("{{}}");
    Ok(())
}
